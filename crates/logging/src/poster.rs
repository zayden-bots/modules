use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use moka::sync::Cache;
use serenity::all::{GuildId, Http, HttpError, JsonErrorCode, StatusCode, UserId};
use tokio::time::{Instant, sleep, timeout_at};
use tracing::warn;
use zayden_app::applications::ApplicationStore;
use zayden_app::mod_log::{Channels, Choice, Source, choose, lock};
use zayden_app::state::AppState;
use zayden_core::mod_log::{Entry, Unsent, mention, post_now, post_once};
use zayden_core::{HandlerError, Identity, Post, as_i64, as_u64, limits};

use crate::messages::Buffer;
use crate::queue::{Actor, Batch, Item, Queue};

const EVERY: Duration = Duration::from_secs(5);
const MOST_DOUBLINGS: u32 = 6;
const LOOKUPS_WITHIN: Duration = Duration::from_secs(10);
const REFUSED_FOR: Duration = Duration::from_mins(1);
const REFUSED_CAPACITY: u64 = 4_096;
const BOTS_CAPACITY: u64 = 10_000;

pub struct Memory {
    pub queue: Queue,
    pub messages: Buffer,
    refused: Cache<i64, ()>,
    bots: Cache<UserId, bool>,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            queue: Queue::default(),
            messages: Buffer::default(),
            refused: Cache::builder()
                .time_to_live(REFUSED_FOR)
                .max_capacity(REFUSED_CAPACITY)
                .build(),
            bots: Cache::new(BOTS_CAPACITY),
        }
    }
}

#[derive(Clone)]
pub struct Poster {
    pub http: Arc<Http>,
    pub app: Arc<AppState>,
    pub memory: Arc<Memory>,
    pub me: Identity,
}

impl Poster {
    pub fn push(&self, guild: GuildId, item: Item) {
        if self.memory.queue.push(guild, item) {
            tokio::spawn(self.clone().run(guild));
        }
    }

    pub async fn run(self, guild: GuildId) {
        let mut doublings = 0;
        loop {
            sleep(EVERY * 2_u32.pow(doublings)).await;
            match self.step(guild, doublings).await {
                Some(next) => doublings = next,
                None => return,
            }
        }
    }

    pub async fn step(&self, guild: GuildId, doublings: u32) -> Option<u32> {
        let mut batch = self.memory.queue.take(guild)?;
        let Err(error) = self.post(guild, &mut batch).await else {
            return Some(0);
        };
        warn!(?error, %guild, "log entries have to wait");
        self.memory.queue.put_back(guild, batch);
        Some(MOST_DOUBLINGS.min(doublings + 1))
    }

    pub async fn post(
        &self,
        guild: GuildId,
        batch: &mut Batch,
    ) -> Result<(), HandlerError> {
        let (db, id) = (&self.app.db, as_i64(guild.get()));
        let channels = Channels::load(db, id).await?;
        batch.retain(|source, _| channels.channel(source).is_some());
        if batch.is_empty() {
            return Ok(());
        }
        if !self.serves(id).await? {
            *batch = Batch::default();
            return Ok(());
        }
        let left_out = self.left_out(id, batch).await?;
        batch.retain(|_, by| by.is_none_or(|by| !left_out.contains(&by.id)));

        let mut failed = None;
        let mut unsent = Vec::new();
        for (to, entries) in by_channel(std::mem::take(batch), &channels) {
            for message in messages(entries) {
                if !to.is_private {
                    self.send(id, to.channel, &message).await;
                    continue;
                }
                if failed.is_none() {
                    failed = self.send_private(id, to.channel, &message).await;
                }
                if failed.is_some() {
                    unsent.extend(message);
                }
            }
        }
        let Some(error) = failed else {
            return Ok(());
        };
        batch.items = unsent
            .into_iter()
            .map(|entry| Item { source: Source::Messages, by: None, entry })
            .collect();
        Err(error)
    }

    pub async fn serves(&self, guild: i64) -> Result<bool, HandlerError> {
        let serving = self.app.serving.resolve(guild, self.me.slot).await?;
        let me = self.me.application_id.get();
        Ok(serving.is_some_and(|bot| bot.application_id == me))
    }

    async fn left_out(
        &self,
        guild: i64,
        batch: &Batch,
    ) -> Result<HashSet<UserId>, HandlerError> {
        let ours = ApplicationStore::present_in_guild(&self.app.db, guild)
            .await
            .map_err(HandlerError::new)?;
        let mut left_out: HashSet<UserId> =
            ours.iter().map(|bot| UserId::new(as_u64(bot.bot_user_id))).collect();

        if self.app.settings.logging.get(guild).await?.skip_bots {
            let items = batch.items.iter().filter_map(|item| item.by);
            let missed = batch.missed.keys().filter_map(|(_, by)| *by);
            let by: HashSet<Actor> = items.chain(missed).collect();
            // Together, because Discord limits the rate of all lookups as one.
            let until = Instant::now() + LOOKUPS_WITHIN;
            for Actor { id, bot } in by {
                if left_out.contains(&id) {
                    continue;
                }
                let bot = match bot {
                    Some(bot) => bot,
                    None => self.is_bot(id, until).await,
                };
                if bot {
                    left_out.insert(id);
                }
            }
        }
        Ok(left_out)
    }

    async fn is_bot(&self, user: UserId, until: Instant) -> bool {
        if let Some(known) = self.memory.bots.get(&user) {
            return known;
        }
        let found = match timeout_at(until, self.http.get_user(user)).await {
            Ok(found) => found.map_err(HandlerError::from),
            Err(elapsed) => Err(HandlerError::new(elapsed)),
        };
        match found {
            Ok(found) => {
                self.memory.bots.insert(user, found.bot());
                found.bot()
            },
            Err(error) => {
                warn!(?error, %user, "not known whether this is a bot, logging it");
                false
            },
        }
    }

    async fn send(&self, guild: i64, channel: i64, entries: &[Entry]) {
        if self.memory.refused.contains_key(&channel) {
            return;
        }
        let (http, db, slot) = (&self.http, &self.app.db, self.me.slot);
        let post = together(entries);
        let sent = post_now(http, db, guild, slot, channel, post).await;
        if let Err(error) = sent {
            self.lost(channel, entries, &error);
        }
    }

    async fn send_private(
        &self,
        guild: i64,
        channel: i64,
        entries: &[Entry],
    ) -> Option<HandlerError> {
        if self.memory.refused.contains_key(&channel) {
            return None;
        }
        match post_once(&self.http, channel, together(entries)).await {
            Ok(()) => None,
            Err(Unsent::Refused(error)) => {
                self.lost(channel, entries, &error);
                if is_deleted(&error)
                    && let Err(error) = self.stop_messages(guild, channel).await
                {
                    warn!(?error, guild, "messages are still kept for no channel");
                }
                None
            },
            Err(Unsent::Failed(error)) => Some(error),
        }
    }

    async fn stop_messages(&self, guild: i64, channel: i64) -> sqlx::Result<()> {
        let mut tx = self.app.db.begin().await?;
        lock(&mut tx, guild).await?;
        let now = Channels::load(&mut *tx, guild).await?.choice(Source::Messages);
        if now == Choice::Channel(channel) {
            choose(&mut tx, guild, Source::Messages, Choice::Off).await?;
        }
        tx.commit().await
    }

    fn lost(&self, channel: i64, entries: &[Entry], error: &HandlerError) {
        if let HandlerError::Discord(refused) = error
            && cannot_post(refused)
        {
            self.memory.refused.insert(channel, ());
        }
        warn!(?error, channel, lost = entries.len(), "log entries lost");
    }
}

fn together(entries: &[Entry]) -> Post<'static> {
    entries.iter().fold(Post::default(), |post, entry| post.embed(entry.embed()))
}

fn is_deleted(error: &HandlerError) -> bool {
    matches!(
        error,
        HandlerError::Discord(serenity::Error::Http(
            HttpError::UnsuccessfulRequest(answer)
        )) if answer.error.code == JsonErrorCode::UnknownChannel
    )
}

fn cannot_post(error: &serenity::Error) -> bool {
    let serenity::Error::Http(error) = error else {
        return false;
    };
    matches!(
        error.status_code(),
        Some(StatusCode::FORBIDDEN | StatusCode::NOT_FOUND)
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Destination {
    channel: i64,
    is_private: bool,
}

fn by_channel(
    mut batch: Batch,
    channels: &Channels,
) -> Vec<(Destination, Vec<Entry>)> {
    let mut sorted: Vec<(Destination, Vec<Entry>)> = Vec::new();
    let mut add = |source, entry| {
        let Some(channel) = channels.channel(source) else {
            return;
        };
        let is_private = source == Source::Messages;
        let to = Destination { channel, is_private };
        match sorted.iter_mut().find(|(known, _)| *known == to) {
            Some((_, entries)) => entries.push(entry),
            None => sorted.push((to, vec![entry])),
        }
    };

    // Joins and voice read the database before they queue, so they can swap.
    batch.items.sort_by_key(|item| item.entry.happened());
    for item in batch.items {
        add(item.source, item.entry);
    }
    for source in Source::EACH {
        let whose = batch.missed.iter().filter(|((missed, _), _)| *missed == source);
        let mut whose: Vec<_> =
            whose.map(|(&(_, by), &count)| (count, by)).collect();
        if whose.is_empty() {
            continue;
        }
        whose.sort_unstable_by(|one, other| other.cmp(one));
        let total: usize = whose.iter().map(|(count, _)| count).sum();
        let mut lines: Vec<_> = whose
            .into_iter()
            .map(|(count, by)| {
                let by = by.map(|by| mention(as_i64(by.id.get())));
                format!("{}: {count}", by.as_deref().unwrap_or("Unknown"))
            })
            .collect();
        if matches!(source, Source::Server | Source::Members) {
            let hint = "-# Server Settings > Audit Log has all of them.";
            lines.insert(0, hint.to_owned());
        }
        let entry = Entry::new("Too much at once")
            .line(source.label(), format!("{total} more"))
            .body(&lines.join("\n"));
        add(source, entry);
    }
    sorted
}

#[must_use]
pub fn messages(entries: Vec<Entry>) -> Vec<Vec<Entry>> {
    let mut messages: Vec<Vec<Entry>> = Vec::new();
    let mut room = 0;
    for entry in entries {
        let size = entry.size();
        match messages.last_mut() {
            Some(last) if last.len() < limits::message::EMBEDS && size <= room => {
                room -= size;
                last.push(entry);
            },
            _ => {
                room = limits::message::EMBEDS_TEXT.saturating_sub(size);
                messages.push(vec![entry]);
            },
        }
    }
    messages
}
