use std::time::Duration;

use moka::sync::Cache;

use crate::settings::ConfigCache;

pub struct CountingState {
    pub config: ConfigCache,
    pub edit_reposts: Cache<u64, ()>,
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
        }
    }
}

impl Default for CountingState {
    fn default() -> Self {
        Self::new()
    }
}
