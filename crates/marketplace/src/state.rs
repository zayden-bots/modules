use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::config::GuildSettings;
use zayden_app::reputation::Member;
use zayden_core::Cooldowns;
use zayden_core::cooldown::Lease;

use crate::store;
use crate::tasks::RENAME_LIMIT;

const CAPACITY: u64 = 10_000;
const REPORT_EVERY: Duration = Duration::from_mins(1);
/// The preview of a link follows its message within seconds.
const SAME_REPLY: Duration = Duration::from_mins(10);
/// How often one person's messages in one post are saved as a sign of life.
const NOTED_EVERY: Duration = Duration::from_hours(1);

pub struct MarketState {
    threads: GuildSettings<(i64, Slot), Arc<HashSet<i64>>>,
    reports: Cooldowns<(i64, i64)>,
    flagged: Cooldowns<(u64, i64)>,
    renames: Cooldowns<i64>,
    noted: Cooldowns<(i64, i64)>,
    /// Servers that are caught up since the bot connected, with the threads that
    /// couldn't be read.
    caught_up: Mutex<HashMap<i64, HashSet<i64>>>,
}

impl Default for MarketState {
    fn default() -> Self {
        Self {
            threads: GuildSettings::new(CAPACITY),
            reports: Cooldowns::with_capacity(CAPACITY),
            flagged: Cooldowns::with_capacity(CAPACITY),
            renames: Cooldowns::with_capacity(CAPACITY),
            noted: Cooldowns::with_capacity(CAPACITY),
            caught_up: Mutex::default(),
        }
    }
}

impl MarketState {
    pub(crate) async fn owns(
        &self,
        pool: &PgPool,
        guild: i64,
        slot: Slot,
        thread: i64,
    ) -> sqlx::Result<bool> {
        let key = (guild, slot);
        if let Some(threads) = self.threads.get(&key).await {
            return Ok(threads.contains(&thread));
        }
        let threads: HashSet<i64> =
            store::threads(pool, guild, slot).await?.into_iter().collect();
        let found = threads.contains(&thread);
        self.threads.insert(key, Arc::new(threads)).await;
        Ok(found)
    }

    pub(crate) async fn forget(&self, guild: i64, slot: Slot) {
        self.threads.invalidate(&(guild, slot)).await;
    }

    pub(crate) fn begin_rename(&self, listing: i64) -> Option<Lease> {
        self.renames.try_acquire(listing, RENAME_LIMIT.unsigned_abs()).ok()
    }

    pub(crate) fn end_rename(&self, listing: i64, lease: Lease) {
        self.renames.release(listing, lease);
    }

    pub(crate) fn is_new_flag(&self, message: u64, version: i64) -> bool {
        self.flagged.try_acquire((message, version), SAME_REPLY).is_ok()
    }

    pub(crate) fn begin_note(&self, thread: i64, author: i64) -> Option<Lease> {
        self.noted.try_acquire((thread, author), NOTED_EVERY).ok()
    }

    pub(crate) fn end_note(&self, thread: i64, author: i64, lease: Lease) {
        self.noted.release((thread, author), lease);
    }

    fn guilds(&self) -> MutexGuard<'_, HashMap<i64, HashSet<i64>>> {
        self.caught_up.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn fall_behind(&self, guild: i64) {
        self.guilds().remove(&guild);
    }

    pub(crate) fn catch_up(&self, guild: i64, unread: HashSet<i64>) {
        self.guilds().insert(guild, unread);
    }

    pub(crate) fn is_caught_up(&self, guild: i64) -> bool {
        self.guilds().contains_key(&guild)
    }

    pub(crate) fn has_read(&self, guild: i64, thread: i64) -> bool {
        self.guilds().get(&guild).is_some_and(|unread| !unread.contains(&thread))
    }

    pub(crate) fn may_report(&self, member: Member) -> bool {
        self.reports.try_acquire((member.guild, member.user), REPORT_EVERY).is_ok()
    }
}
