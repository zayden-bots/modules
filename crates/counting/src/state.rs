use std::sync::Arc;
use std::time::Duration;

use moka::sync::Cache;
use tokio::sync::Mutex;
use tokio::sync::mpsc::Sender;

use crate::settings::ConfigCache;
use crate::webhook::RepostJob;

pub struct CountingState {
    pub config: ConfigCache,
    pub edit_reposts: Cache<u64, ()>,
    pub pro: moka::future::Cache<u64, bool>,
    pub webhook_backoff: Cache<i64, ()>,
    pub(crate) apply_locks: Cache<i64, Arc<Mutex<()>>>,
    pub(crate) reposters: Cache<i64, Sender<RepostJob>>,
}

impl CountingState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            config: ConfigCache::new(),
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
        }
    }
}

impl Default for CountingState {
    fn default() -> Self {
        Self::new()
    }
}
