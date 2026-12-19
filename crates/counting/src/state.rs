use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use moka::sync::Cache;
use tokio::sync::Mutex;
use tokio::sync::mpsc::Sender;
use zayden_app::applications::Slot;

use crate::automation_store::AutomationCache;
use crate::filter::FilterCache;
use crate::global::{GlobalPage, NameKey};
use crate::leaderboard::{Board, Period};
use crate::settings::ConfigCache;
use crate::tasks::{SYNC_DELAY_SECS, TOPIC_DELAY_SECS};
use crate::webhook::RepostJob;

pub struct CountingState {
    pub config: ConfigCache,
    pub automation: AutomationCache,
    pub filters: FilterCache,
    pub edit_reposts: Cache<u64, ()>,
    pub pro: moka::future::Cache<u64, bool>,
    pub webhook_backoff: Cache<i64, ()>,
    pub(crate) apply_locks: Cache<i64, Arc<Mutex<()>>>,
    pub(crate) reposters: Cache<i64, Sender<RepostJob>>,
    pub(crate) sync_pending: moka::future::Cache<i64, ()>,
    pub(crate) topic_pending: moka::future::Cache<i64, ()>,
    pub topic_edited: moka::future::Cache<i64, Timestamp>,
    pub topic_last: moka::future::Cache<i64, String>,
    pub(crate) sync_locks: Cache<i64, Arc<Mutex<()>>>,
    pub global_pages:
        moka::future::Cache<(Slot, Board, Period, u32), Arc<GlobalPage>>,
    pub names: moka::future::Cache<NameKey, Arc<str>>,
}

const fn secs(value: i64) -> Duration {
    Duration::from_secs(value.unsigned_abs())
}

impl CountingState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            config: ConfigCache::new(),
            automation: AutomationCache::new(),
            filters: FilterCache::new(),
            edit_reposts: Cache::builder()
                .max_capacity(10_000)
                .time_to_live(Duration::from_mins(60))
                .build(),
            pro: moka::future::Cache::builder()
                .max_capacity(10_000)
                .time_to_live(Duration::from_mins(10))
                .build(),
            webhook_backoff: Cache::builder()
                .max_capacity(10_000)
                .time_to_live(Duration::from_mins(10))
                .build(),
            apply_locks: Cache::builder()
                .max_capacity(10_000)
                .time_to_idle(Duration::from_mins(10))
                .build(),
            reposters: Cache::builder()
                .max_capacity(10_000)
                .time_to_idle(Duration::from_mins(10))
                .build(),
            sync_pending: moka::future::Cache::builder()
                .max_capacity(50_000)
                .time_to_live(secs(SYNC_DELAY_SECS))
                .build(),
            topic_pending: moka::future::Cache::builder()
                .max_capacity(50_000)
                .time_to_live(secs(TOPIC_DELAY_SECS))
                .build(),
            topic_edited: moka::future::Cache::builder()
                .max_capacity(50_000)
                .time_to_live(Duration::from_mins(10))
                .build(),
            topic_last: moka::future::Cache::builder()
                .max_capacity(50_000)
                .time_to_live(Duration::from_mins(60))
                .build(),
            sync_locks: Cache::builder()
                .max_capacity(10_000)
                .time_to_idle(Duration::from_mins(10))
                .build(),
            global_pages: moka::future::Cache::builder()
                .max_capacity(512)
                .time_to_live(Duration::from_mins(5))
                .build(),
            names: moka::future::Cache::builder()
                .max_capacity(20_000)
                .time_to_live(Duration::from_mins(60))
                .build(),
        }
    }

    pub(crate) fn channel_lock(&self, channel_id: i64) -> Arc<Mutex<()>> {
        self.sync_locks.get_with(channel_id, || Arc::new(Mutex::new(())))
    }
}

impl Default for CountingState {
    fn default() -> Self {
        Self::new()
    }
}
