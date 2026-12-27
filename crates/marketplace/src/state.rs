use std::collections::HashSet;
use std::sync::Arc;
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

pub(crate) struct MarketState {
    threads: GuildSettings<(i64, Slot), Arc<HashSet<i64>>>,
    reports: Cooldowns<(i64, i64)>,
    flagged: Cooldowns<(u64, i64)>,
    renames: Cooldowns<i64>,
}

impl MarketState {
    pub(crate) fn new() -> Self {
        Self {
            threads: GuildSettings::new(CAPACITY),
            reports: Cooldowns::with_capacity(CAPACITY),
            flagged: Cooldowns::with_capacity(CAPACITY),
            renames: Cooldowns::with_capacity(CAPACITY),
        }
    }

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

    pub(crate) fn may_report(&self, member: Member) -> bool {
        self.reports.try_acquire((member.guild, member.user), REPORT_EVERY).is_ok()
    }
}
