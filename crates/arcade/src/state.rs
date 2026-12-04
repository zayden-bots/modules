use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use moka::ops::compute::Op;
use moka::sync::Cache;
use zayden_core::Cooldowns;

use crate::settings::ConfigCache;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrambleRound {
    pub round: u64,
    pub word: String,
    pub message_id: Option<u64>,
    pub deadline: Timestamp,
}

pub struct ScrambleStore {
    cache: Cache<u64, Arc<ScrambleRound>>,
}

impl ScrambleStore {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: Cache::builder()
                .max_capacity(10_000)
                .time_to_live(Duration::from_mins(5))
                .build(),
        }
    }

    #[must_use]
    pub fn start(&self, channel_id: u64, round: ScrambleRound) -> bool {
        let mut started = false;
        self.cache.entry(channel_id).and_compute_with(|existing| match existing {
            Some(entry) if entry.value().deadline >= Timestamp::now() => Op::Nop,
            _ => {
                started = true;
                Op::Put(Arc::new(round))
            },
        });
        started
    }

    #[must_use]
    pub fn current(&self, channel_id: u64) -> Option<Arc<ScrambleRound>> {
        self.cache.get(&channel_id)
    }

    pub fn set_message(&self, channel_id: u64, round: u64, message_id: u64) {
        self.cache.entry(channel_id).and_compute_with(|existing| match existing {
            Some(entry) if entry.value().round == round => {
                let mut updated = ScrambleRound::clone(entry.value());
                updated.message_id = Some(message_id);
                Op::Put(Arc::new(updated))
            },
            _ => Op::Nop,
        });
    }

    #[must_use]
    pub fn finish(&self, channel_id: u64, round: u64) -> bool {
        let mut removed = false;
        self.cache.entry(channel_id).and_compute_with(|existing| match existing {
            Some(entry) if entry.value().round == round => {
                removed = true;
                Op::Remove
            },
            _ => Op::Nop,
        });
        removed
    }
}

impl Default for ScrambleStore {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Claims {
    cache: Cache<u64, ()>,
}

impl Claims {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: Cache::builder()
                .max_capacity(10_000)
                .time_to_live(Duration::from_mins(10))
                .build(),
        }
    }

    #[must_use]
    pub fn claim(&self, message_id: u64) -> bool {
        self.cache.entry(message_id).or_insert(()).is_fresh()
    }

    #[must_use]
    pub fn is_claimed(&self, message_id: u64) -> bool {
        self.cache.contains_key(&message_id)
    }
}

impl Default for Claims {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ArcadeState {
    pub config: ConfigCache,
    pub pie_gap: Cooldowns<u64>,
    pub pie_claims: Claims,
    pub hangman_wins: Claims,
    pub scrambles: ScrambleStore,
}

impl ArcadeState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            config: ConfigCache::new(),
            pie_gap: Cooldowns::new(),
            pie_claims: Claims::new(),
            hangman_wins: Claims::new(),
            scrambles: ScrambleStore::new(),
        }
    }
}

impl Default for ArcadeState {
    fn default() -> Self {
        Self::new()
    }
}
