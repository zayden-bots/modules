use std::sync::Arc;
use std::time::Duration;

use contracts::{Entry, Place, Subject};
use futures::future::join_all;
use moka::future::Cache;
use serenity::all::{GuildId, Http, UserId};
use zayden_core::display_safe;
use zayden_core::names::{guild_name, user_name};

const CAPACITY: u64 = 20_000;
const TTL: Duration = Duration::from_mins(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameKey {
    User(UserId),
    Guild(GuildId),
}

/// How an entry's subject is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Label {
    Mention(Arc<str>),
    /// Must be looked up over HTTP.
    Name(NameKey),
}

impl Label {
    /// Global boards name users, because Discord only renders mentions of members.
    #[must_use]
    pub fn of(place: Place, subject: Subject) -> Self {
        match (place, subject) {
            (Place::Global, Subject::User(id)) => Self::Name(NameKey::User(id)),
            (_, Subject::Guild(id)) => Self::Name(NameKey::Guild(id)),
            (_, Subject::User(id)) => Self::Mention(format!("<@{id}>").into()),
            (_, Subject::Channel(id)) => Self::Mention(format!("<#{id}>").into()),
        }
    }
}

pub struct Names {
    cache: Cache<NameKey, Arc<str>>,
}

impl Default for Names {
    fn default() -> Self {
        Self::new()
    }
}

impl Names {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: Cache::builder().max_capacity(CAPACITY).time_to_live(TTL).build(),
        }
    }

    /// One text per entry, in order; names missing from the cache are fetched.
    pub async fn resolve(
        &self,
        http: &Http,
        place: Place,
        entries: &[Entry],
    ) -> Vec<Arc<str>> {
        let subjects = entries.iter().map(|entry| entry.subject);
        self.label(http, place, subjects).await
    }

    pub async fn label(
        &self,
        http: &Http,
        place: Place,
        subjects: impl Iterator<Item = Subject> + Send,
    ) -> Vec<Arc<str>> {
        join_all(subjects.map(async |subject| match Label::of(place, subject) {
            Label::Mention(mention) => mention,
            Label::Name(key) => self.cache.get_with(key, fetch(http, key)).await,
        }))
        .await
    }
}

async fn fetch(http: &Http, key: NameKey) -> Arc<str> {
    let (name, unknown) = match key {
        NameKey::User(id) => (user_name(http, id).await, "Unknown user"),
        NameKey::Guild(id) => (guild_name(http, id).await, "Unknown server"),
    };
    name.map_or_else(|| Arc::from(unknown), |raw| display_safe(&raw).into())
}
