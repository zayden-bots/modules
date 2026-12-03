pub mod most_likely;
pub mod press_f;
pub mod tally;
pub mod trivia;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use moka::sync::Cache;

pub struct RoundStore<T> {
    cache: Cache<u64, Arc<Mutex<T>>>,
}

impl<T: Send + Sync + 'static> RoundStore<T> {
    #[must_use]
    pub fn new(time_to_idle: Duration) -> Self {
        Self {
            cache: Cache::builder()
                .max_capacity(20_000)
                .time_to_idle(time_to_idle)
                .build(),
        }
    }

    pub fn insert(&self, state: T) -> u64 {
        let mut id = rand::random::<u64>();
        while self.cache.contains_key(&id) {
            id = rand::random::<u64>();
        }
        self.cache.insert(id, Arc::new(Mutex::new(state)));
        id
    }

    pub fn with<R>(&self, round: u64, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let slot = self.cache.get(&round)?;
        let mut guard = slot.lock().unwrap_or_else(PoisonError::into_inner);
        Some(f(&mut guard))
    }
}
