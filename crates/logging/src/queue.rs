use std::collections::HashMap;
use std::collections::hash_map::Entry as Slot;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serenity::all::audit_log::AuditLogEntry;
use serenity::all::{GuildId, User, UserId};
use zayden_app::mod_log::Source;
use zayden_core::mod_log::Entry;

use crate::audit;

pub const MOST_WAITING: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Actor {
    pub id: UserId,
    pub bot: Option<bool>,
}

impl Actor {
    #[must_use]
    pub const fn unknown(id: UserId) -> Self {
        Self { id, bot: None }
    }

    #[must_use]
    pub fn seen(user: &User) -> Self {
        Self { id: user.id, bot: Some(user.bot()) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub source: Source,
    pub by: Option<Actor>,
    pub entry: Entry,
}

impl Item {
    #[must_use]
    pub fn audited(guild: GuildId, audited: &AuditLogEntry) -> Option<Self> {
        let (source, entry) = audit::entry(guild, audited)?;
        Some(Self { source, by: audited.user_id.map(Actor::unknown), entry })
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Batch {
    pub items: Vec<Item>,
    pub missed: HashMap<(Source, Option<Actor>), usize>,
}

impl Batch {
    fn add(&mut self, item: Item) {
        let waiting = self.items.iter().filter(|other| other.source == item.source);
        if waiting.count() < MOST_WAITING {
            self.items.push(item);
        } else {
            *self.missed.entry((item.source, item.by)).or_default() += 1;
        }
    }

    fn put_before(&mut self, earlier: Self) {
        let since = std::mem::replace(self, earlier);
        for item in since.items {
            self.add(item);
        }
        for (whose, count) in since.missed {
            *self.missed.entry(whose).or_default() += count;
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.missed.is_empty()
    }

    pub fn retain(&mut self, keep: impl Fn(Source, Option<Actor>) -> bool) {
        self.items.retain(|item| keep(item.source, item.by));
        self.missed.retain(|(source, by), _| keep(*source, *by));
    }
}

#[derive(Debug, Default)]
pub struct Queue(Mutex<HashMap<GuildId, Batch>>);

impl Queue {
    fn lock(&self) -> MutexGuard<'_, HashMap<GuildId, Batch>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn push(&self, guild: GuildId, item: Item) -> bool {
        let mut guilds = self.lock();
        let first = !guilds.contains_key(&guild);
        guilds.entry(guild).or_default().add(item);
        first
    }

    pub fn put_back(&self, guild: GuildId, batch: Batch) {
        self.lock().entry(guild).or_default().put_before(batch);
    }

    pub fn take(&self, guild: GuildId) -> Option<Batch> {
        match self.lock().entry(guild) {
            Slot::Occupied(mut slot) if !slot.get().is_empty() => {
                Some(std::mem::take(slot.get_mut()))
            },
            Slot::Occupied(slot) => {
                slot.remove();
                None
            },
            Slot::Vacant(_) => None,
        }
    }
}
