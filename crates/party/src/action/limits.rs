use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use zayden_core::cooldown::Cooldowns;

pub const EMOTE_COOLDOWN: Duration = Duration::from_secs(5);
pub const REPORT_COOLDOWN: Duration = Duration::from_secs(60);
const LIST_TTL: Duration = Duration::from_hours(6);
const LIST_CAPACITY: u64 = 256;

pub struct Actions {
    pub(crate) lists: Cache<String, Arc<[String]>>,
    reports: Cooldowns<u64>,
}

impl Actions {
    #[must_use]
    pub fn new() -> Self {
        Self {
            lists: Cache::builder()
                .max_capacity(LIST_CAPACITY)
                .time_to_live(LIST_TTL)
                .build(),
            reports: Cooldowns::new(),
        }
    }

    #[must_use]
    pub fn try_report(&self, user: u64) -> bool {
        self.reports.try_acquire(user, REPORT_COOLDOWN).is_ok()
    }
}

impl Default for Actions {
    fn default() -> Self {
        Self::new()
    }
}
