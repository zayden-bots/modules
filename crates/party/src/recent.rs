use std::collections::VecDeque;
use std::time::Duration;

use moka::sync::Cache;
use zayden_app::applications::Slot;

use crate::kind::PromptKind;

pub const WINDOW: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RecentKey {
    pub guild_id: Option<i64>,
    pub slot: Slot,
    pub kind: PromptKind,
}

pub struct RecentDraws {
    cache: Cache<RecentKey, VecDeque<i64>>,
}

impl RecentDraws {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: Cache::builder()
                .max_capacity(10_000)
                .time_to_idle(Duration::from_hours(6))
                .build(),
        }
    }

    #[must_use]
    pub fn exclusions(&self, key: RecentKey) -> Vec<i64> {
        self.cache.get(&key).map_or_else(Vec::new, Vec::from)
    }

    pub fn record(&self, key: RecentKey, id: i64) {
        let mut recent = self.cache.get(&key).unwrap_or_default();
        recent.push_back(id);
        while recent.len() > WINDOW {
            recent.pop_front();
        }
        self.cache.insert(key, recent);
    }
}

impl Default for RecentDraws {
    fn default() -> Self {
        Self::new()
    }
}
