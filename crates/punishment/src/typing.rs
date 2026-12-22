use std::time::{Duration, Instant};

use moka::sync::Cache;

use crate::lines::typing_floor;

const FORGET_AFTER: Duration = Duration::from_mins(5);
const CAPACITY: u64 = 10_000;

/// When each member first started typing since their last message in a thread.
pub struct TypingTracker {
    started: Cache<(i64, i64), Instant>,
}

impl TypingTracker {
    #[must_use]
    pub fn new() -> Self {
        Self {
            started: Cache::builder()
                .max_capacity(CAPACITY)
                .time_to_live(FORGET_AFTER)
                .build(),
        }
    }

    pub fn start(&self, thread_id: i64, user_id: i64, now: Instant) {
        self.started.entry((thread_id, user_id)).or_insert(now);
    }

    /// Time from the first typing event to `now`; `None` when there was none.
    #[must_use]
    pub fn take(
        &self,
        thread_id: i64,
        user_id: i64,
        now: Instant,
    ) -> Option<Duration> {
        self.started
            .remove(&(thread_id, user_id))
            .map(|started| now.saturating_duration_since(started))
    }
}

impl Default for TypingTracker {
    fn default() -> Self {
        Self::new()
    }
}

/// A hint, not proof: dictation and swipe keyboards are quick too.
/// No typing event at all says nothing, because clients may not send one.
#[must_use]
pub fn looks_pasted(text: &str, typed_for: Option<Duration>) -> bool {
    typed_for.is_some_and(|gap| gap.saturating_mul(3) < typing_floor(text))
}
