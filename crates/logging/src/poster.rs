use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use moka::sync::Cache;
use serenity::all::{GuildId, Http, StatusCode, UserId};
use tokio::time::{Instant, sleep, timeout_at};
use tracing::warn;
use zayden_app::applications::ApplicationStore;
use zayden_app::mod_log::{Channels, Source};
use zayden_app::state::AppState;
use zayden_core::mod_log::{Entry, mention, post_now};
use zayden_core::{HandlerError, Identity, Post, as_i64, as_u64, limits};

use crate::queue::{Batch, Queue};

const EVERY: Duration = Duration::from_secs(5);
const MOST_DOUBLINGS: u32 = 6;
const LOOKUPS_WITHIN: Duration = Duration::from_secs(10);
const REFUSED_FOR: Duration = Duration::from_mins(1);
const REFUSED_CAPACITY: u64 = 4_096;
const BOTS_CAPACITY: u64 = 10_000;

pub struct Memory {
    pub queue: Queue,
    refused: Cache<i64, ()>,
    bots: Cache<UserId, bool>,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            queue: Queue::default(),
            refused: Cache::builder()
                .time_to_live(REFUSED_FOR)
                .max_capacity(REFUSED_CAPACITY)
                .build(),
            bots: Cache::new(BOTS_CAPACITY),
        }
    }
}

pub struct Poster {
    pub http: Arc<Http>,
    pub app: Arc<AppState>,
    pub memory: Arc<Memory>,
    pub me: Identity,
}

impl Poster {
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
        batch.retain(|_, by| by.is_none_or(|by| !left_out.contains(&by)));

        for (channel, entries) in by_channel(std::mem::take(batch), &channels) {
            for message in messages(entries) {
                self.send(id, channel, &message).await;
            }
        }
        Ok(())
    }

    async fn serves(&self, guild: i64) -> Result<bool, HandlerError> {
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
            let by: HashSet<UserId> = items.chain(missed).collect();
            // Together, because Discord limits the rate of all lookups as one.
            let until = Instant::now() + LOOKUPS_WITHIN;
            for user in by {
                if !left_out.contains(&user) && self.is_bot(user, until).await {
                    left_out.insert(user);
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
        let post = entries
            .iter()
            .fold(Post::default(), |post, entry| post.embed(entry.embed()));
        let (http, db, slot) = (&self.http, &self.app.db, self.me.slot);
        let Err(error) = post_now(http, db, guild, slot, channel, post).await else {
            return;
        };
        if let HandlerError::Discord(refused) = &error
            && cannot_post(refused)
        {
            self.memory.refused.insert(channel, ());
        }
        warn!(?error, guild, channel, lost = entries.len(), "log entries lost");
    }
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

fn by_channel(batch: Batch, channels: &Channels) -> Vec<(i64, Vec<Entry>)> {
    let mut sorted: Vec<(i64, Vec<Entry>)> = Vec::new();
    let mut add = |source, entry| {
        let Some(channel) = channels.channel(source) else {
            return;
        };
        match sorted.iter_mut().find(|(known, _)| *known == channel) {
            Some((_, entries)) => entries.push(entry),
            None => sorted.push((channel, vec![entry])),
        }
    };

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
                let by = by.map(|by| mention(as_i64(by.get())));
                format!("{}: {count}", by.as_deref().unwrap_or("Unknown"))
            })
            .collect();
        lines
            .insert(0, "-# Server Settings > Audit Log has all of them.".to_owned());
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
