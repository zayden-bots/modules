use std::sync::{Mutex, MutexGuard, PoisonError};

use tracing::warn;

use super::Happened;

pub const MOST_WAITING: usize = 20_000;

#[derive(Debug, Default)]
struct State {
    waiting: Vec<Happened>,
    lost: usize,
    is_read: bool,
}

#[derive(Debug, Default)]
pub struct Buffer(Mutex<State>);

impl Buffer {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn push(&self, happened: Happened) -> bool {
        let mut state = self.lock();
        if state.waiting.len() < MOST_WAITING {
            state.waiting.push(happened);
        } else {
            state.lost += 1;
        }
        !std::mem::replace(&mut state.is_read, true)
    }

    pub fn put_back(&self, mut earlier: Vec<Happened>) {
        let mut state = self.lock();
        earlier.append(&mut state.waiting);
        state.lost += earlier.len().saturating_sub(MOST_WAITING);
        earlier.truncate(MOST_WAITING);
        state.waiting = earlier;
    }

    pub fn take(&self) -> Option<Vec<Happened>> {
        let mut state = self.lock();
        let lost = std::mem::take(&mut state.lost);
        if lost > 0 {
            warn!(lost, "too many messages at once for the log");
        }
        if state.waiting.is_empty() {
            state.is_read = false;
            return None;
        }
        Some(std::mem::take(&mut state.waiting))
    }
}
