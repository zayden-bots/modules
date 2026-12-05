mod catalog;
mod fetch;
mod limits;

pub use catalog::{
    ADULT,
    Action,
    NEKOBOT_BANNED,
    NEKOBOT_TYPES,
    Provider,
    Source,
    TEEN,
};
pub(crate) use fetch::fetch;
pub use limits::{Actions, EMOTE_COOLDOWN, REPORT_COOLDOWN};
use rand::seq::IndexedRandom;
use serenity::all::{Mentionable, UserId};

use crate::rating::Rating;

pub const MAX_ATTEMPTS: usize = 3;
pub const AUTOCOMPLETE_LIMIT: usize = 25;
const MAX_URL_LEN: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gif {
    pub url: String,
    pub credit: String,
}

pub fn available(rating: Rating) -> impl Iterator<Item = &'static Action> {
    let adult: &'static [Action] = match rating {
        Rating::Teen => &[],
        Rating::Adult => ADULT,
    };
    TEEN.iter().chain(adult)
}

#[must_use]
pub fn find(rating: Rating, name: &str) -> Option<&'static Action> {
    available(rating).find(|action| action.name.eq_ignore_ascii_case(name))
}

#[must_use]
pub fn matching(rating: Rating, query: &str) -> Vec<&'static Action> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return available(rating).take(AUTOCOMPLETE_LIMIT).collect();
    }
    let prefixed =
        available(rating).filter(|action| action.name.starts_with(&query));
    let contained = available(rating).filter(|action| {
        !action.name.starts_with(&query) && action.name.contains(&query)
    });
    prefixed.chain(contained).take(AUTOCOMPLETE_LIMIT).collect()
}

#[must_use]
pub fn nekobot_allowed(kind: &str) -> bool {
    NEKOBOT_TYPES.contains(&kind) && !NEKOBOT_BANNED.contains(&kind)
}

#[must_use]
pub fn allowed_url(provider: Provider, url: &str) -> bool {
    let suffix = match provider {
        Provider::NekosBest => "nekos.best",
        Provider::PurrbotSfw | Provider::PurrbotNsfw => "purrbot.site",
        Provider::Nekobot => "nekobot.xyz",
        Provider::NekosLife => "nekos.life",
    };
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    parsed.scheme() == "https"
        && parsed.host_str().is_some_and(|host| {
            host == suffix || host.ends_with(&format!(".{suffix}"))
        })
        && url.len() <= MAX_URL_LEN
}

#[must_use]
pub fn line(action: &Action, actor: UserId, target: UserId) -> String {
    action
        .template
        .replace("$actor", &actor.mention().to_string())
        .replace("$target", &target.mention().to_string())
}

#[must_use]
pub fn source_for(action: &Action, attempt: usize) -> Option<Source> {
    if action.pool {
        return action.sources.choose(&mut rand::rng()).copied();
    }
    let index = attempt.checked_rem(action.sources.len())?;
    action.sources.get(index).copied()
}

pub async fn first_unblocked<F, FFut, B, BFut>(
    mut fetch: F,
    mut is_blocked: B,
) -> Option<Gif>
where
    F: FnMut(usize) -> FFut,
    FFut: Future<Output = Option<Gif>>,
    B: FnMut(String) -> BFut,
    BFut: Future<Output = bool>,
{
    for attempt in 0..MAX_ATTEMPTS {
        if let Some(gif) = fetch(attempt).await
            && !is_blocked(gif.url.clone()).await
        {
            return Some(gif);
        }
    }
    None
}
