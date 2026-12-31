use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use jiff::SignedDuration;
use serenity::all::GuildId;
use tokio::time::sleep;
use tracing::warn;
use zayden_app::applications::ApplicationStore;
use zayden_app::config::LoggingSettingsRow;
use zayden_app::guilds::GuildOwner;
use zayden_app::logged_messages::{
    Kept,
    LEFT_OUT_FOR,
    Said,
    forget,
    keep,
    read,
    window,
};
use zayden_app::mod_log::{Source, with_channel};
use zayden_core::{HandlerError, as_i64, as_u64, serenity_to_jiff};

use super::{Happened, What, Written, entries};
use crate::poster::Poster;
use crate::queue::Item;

const EVERY: Duration = Duration::from_secs(2);
const MOST_DOUBLINGS: u32 = 7;
/// An older edit isn't what Discord sent the event for.
const JUST_NOW: i64 = 60;

pub struct Recorder(pub Poster);

impl Recorder {
    pub async fn run(self) {
        let mut doublings = 0;
        loop {
            sleep(EVERY * 2_u32.pow(doublings)).await;
            match self.step(doublings).await {
                Some(next) => doublings = next,
                None => return,
            }
        }
    }

    pub async fn step(&self, doublings: u32) -> Option<u32> {
        let batch = self.0.memory.messages.take()?;
        match self.record(&batch).await {
            Ok(items) => {
                for (guild, item) in items {
                    self.0.push(guild, item);
                }
                Some(0)
            },
            Err(error) => {
                warn!(?error, "messages have to wait for the log");
                self.0.memory.messages.put_back(batch);
                Some(MOST_DOUBLINGS.min(doublings + 1))
            },
        }
    }

    pub async fn record(
        &self,
        batch: &[Happened],
    ) -> Result<Vec<(GuildId, Item)>, HandlerError> {
        let app = &self.0.app;
        let servers = self.servers(batch).await?;
        let keyring = app.keyring.as_deref();

        let mut round = Round::default();
        if let Some(keyring) = keyring {
            let earlier: Vec<i64> = batch
                .iter()
                .filter(|happened| servers.contains_key(&happened.guild))
                .flat_map(|happened| happened.what.looks_back())
                .collect();
            if !earlier.is_empty() {
                round.known = read(&app.db, keyring, &earlier).await?;
            }
        }

        let mut items = Vec::new();
        for happened in batch {
            let Some(server) = servers.get(&happened.guild) else {
                continue;
            };
            if server.leaves_out_place(&happened.places) {
                round.drop_known(happened.what.looks_back());
                continue;
            }
            let told = round.follow(server, happened)?;
            items.extend(told.into_iter().map(|item| (happened.guild, item)));
        }

        let (changed, gone) = round.finish();
        if changed.is_empty() && gone.is_empty() {
            return Ok(items);
        }
        let mut tx = app.db.begin().await?;
        if let Some(keyring) = keyring {
            keep(&mut tx, keyring, &changed).await.map_err(HandlerError::new)?;
        }
        forget(&mut *tx, &gone).await?;
        tx.commit().await?;
        Ok(items)
    }

    async fn servers(
        &self,
        batch: &[Happened],
    ) -> Result<HashMap<GuildId, Server>, HandlerError> {
        let app = &self.0.app;
        let guilds: HashSet<GuildId> =
            batch.iter().map(|happened| happened.guild).collect();
        let ids: Vec<i64> = guilds.iter().map(|guild| as_i64(guild.get())).collect();
        let logged = with_channel(&app.db, Source::Messages, &ids).await?;
        let mut servers = HashMap::new();
        if logged.is_empty() {
            return Ok(servers);
        }

        let owners = GuildOwner::of(&app.db, &ids).await?;
        let ours = Arc::new(ApplicationStore::bot_users(&app.db).await?);
        for guild in guilds {
            let id = as_i64(guild.get());
            if !logged.contains(&id) || !self.0.serves(id).await? {
                continue;
            }
            let settings = app.settings.logging.get(id).await?;
            let tier = match owners.get(&id) {
                Some(owner) => {
                    let owner = as_u64(*owner);
                    app.entitlements.server_tier(guild.get(), owner).await
                },
                None => app.entitlements.guild_tier(guild.get()).await,
            };
            let ours = Arc::clone(&ours);
            servers.insert(guild, Server { settings, ours, window: window(tier) });
        }
        Ok(servers)
    }
}

impl What {
    fn looks_back(&self) -> Vec<i64> {
        match self {
            Self::Sent(_) => Vec::new(),
            Self::Changed(message) => vec![message.id],
            Self::Deleted(id) => vec![*id],
            Self::DeletedTogether(ids) => ids.clone(),
        }
    }
}

struct Server {
    settings: Arc<LoggingSettingsRow>,
    ours: Arc<HashSet<i64>>,
    window: SignedDuration,
}

impl Server {
    fn leaves_out_place(&self, places: &[i64]) -> bool {
        let ignored = &self.settings.ignored_channel_ids;
        places.iter().any(|place| ignored.contains(place))
    }

    fn leaves_out_author(&self, said: &Said) -> bool {
        self.ours.contains(&said.author)
            || (said.bot && self.settings.skip_bots)
            || self.settings.ignored_user_ids.contains(&said.author)
    }

    fn said<'a>(&self, message: &'a Written) -> Option<&'a Said> {
        let ignored = &self.settings.ignored_role_ids;
        let has_role = message.roles.iter().any(|role| ignored.contains(role));
        message
            .said
            .as_ref()
            .filter(|said| !has_role && !self.leaves_out_author(said))
    }
}

#[derive(Default)]
struct Round {
    known: HashMap<i64, Kept>,
    changed: HashSet<i64>,
    gone: Vec<i64>,
}

impl Round {
    fn follow(
        &mut self,
        server: &Server,
        happened: &Happened,
    ) -> Result<Vec<Item>, HandlerError> {
        Ok(match &happened.what {
            What::Sent(message) => {
                self.keep(server, happened, message)?;
                Vec::new()
            },
            What::Changed(message) => {
                self.changed(server, happened, message)?.into_iter().collect()
            },
            What::Deleted(id) => {
                let item = match self.forget(happened, *id) {
                    Some(Kept { said: Some(said), .. }) => (!server
                        .leaves_out_author(&said))
                    .then(|| entries::deleted(happened, *id, &said)),
                    Some(Kept { said: None, .. }) => None,
                    None => Some(entries::unknown(happened, *id, server.window)),
                };
                item.into_iter().collect()
            },
            What::DeletedTogether(ids) => {
                let mut unknown = 0;
                let mut texts = Vec::new();
                for id in ids {
                    match self.forget(happened, *id) {
                        Some(Kept { said: Some(said), .. })
                            if !server.leaves_out_author(&said) =>
                        {
                            texts.push((*id, said));
                        },
                        Some(_) => {},
                        None => unknown += 1,
                    }
                }
                entries::deleted_together(happened, texts, unknown)
            },
        })
    }

    fn keep(
        &mut self,
        server: &Server,
        happened: &Happened,
        message: &Written,
    ) -> Result<(), HandlerError> {
        let said = server.said(message).cloned();
        let stays = if said.is_some() { server.window } else { LEFT_OUT_FOR };
        let at = serenity_to_jiff(&happened.at).map_err(HandlerError::new)?;
        let kept = Kept {
            message: message.id,
            guild: as_i64(happened.guild.get()),
            said,
            expires_at: at.checked_add(stays).map_err(HandlerError::new)?,
        };
        self.known.insert(message.id, kept);
        self.changed.insert(message.id);
        Ok(())
    }

    fn changed(
        &mut self,
        server: &Server,
        happened: &Happened,
        message: &Written,
    ) -> Result<Option<Item>, HandlerError> {
        let guild = as_i64(happened.guild.get());
        let known = self.known.get(&message.id).filter(|it| it.guild == guild);
        let before = match known {
            Some(Kept { said: None, .. }) => return Ok(None),
            Some(Kept { said: Some(before), .. }) => {
                let same = message.said.as_ref().is_some_and(|now| {
                    now.text == before.text && now.files == before.files
                });
                if same {
                    return Ok(None);
                }
                Some(before.clone())
            },
            None => {
                let now = happened.at.unix_timestamp();
                let just_edited = message
                    .edited_at
                    .is_some_and(|at| now - at.unix_timestamp() < JUST_NOW);
                if !just_edited {
                    return Ok(None);
                }
                None
            },
        };
        self.keep(server, happened, message)?;
        Ok(server
            .said(message)
            .map(|now| entries::edited(happened, message.id, before.as_ref(), now)))
    }

    fn forget(&mut self, happened: &Happened, message: i64) -> Option<Kept> {
        self.gone.push(message);
        let kept = self.known.remove(&message)?;
        (kept.guild == as_i64(happened.guild.get())).then_some(kept)
    }

    fn drop_known(&mut self, messages: Vec<i64>) {
        for message in &messages {
            self.known.remove(message);
        }
        self.gone.extend(messages);
    }

    fn finish(self) -> (Vec<Kept>, Vec<i64>) {
        let Self { known, changed, gone } = self;
        let changed = known.into_iter().filter(|(id, _)| changed.contains(id));
        (changed.map(|(_, kept)| kept).collect(), gone)
    }
}
