mod catalog;
mod fetch;
mod limits;

pub use catalog::{
    ADULT,
    Action,
    NEKOBOT_BANNED,
    NEKOBOT_IRL,
    NEKOBOT_TYPES,
    NSFWHUB_BANNED,
    NSFWHUB_TYPES,
    Provider,
    SEXCOM_BANNED,
    SEXCOM_TAGS,
    Source,
    Style,
    TEEN,
};
pub use fetch::{fetch, sexcom_media_urls};
pub use limits::{Actions, EMOTE_COOLDOWN, REPORT_COOLDOWN, SEXCOM_PROXY_ENV};
use rand::rng;
use rand::seq::{IndexedRandom, IteratorRandom};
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
pub fn matching(
    rating: Rating,
    style: Option<Style>,
    query: &str,
) -> Vec<&'static Action> {
    let query = query.trim().to_lowercase();
    let styled = || {
        available(rating)
            .filter(move |action| style.is_none_or(|s| action.has_style(s)))
    };
    if query.is_empty() {
        return styled().take(AUTOCOMPLETE_LIMIT).collect();
    }
    let prefixed = styled().filter(|action| action.name.starts_with(&query));
    let contained = styled().filter(|action| {
        !action.name.starts_with(&query) && action.name.contains(&query)
    });
    prefixed.chain(contained).take(AUTOCOMPLETE_LIMIT).collect()
}

#[must_use]
pub fn nekobot_allowed(kind: &str) -> bool {
    NEKOBOT_TYPES.contains(&kind) && !NEKOBOT_BANNED.contains(&kind)
}

#[must_use]
pub fn nsfwhub_allowed(kind: &str) -> bool {
    NSFWHUB_TYPES.contains(&kind) && !NSFWHUB_BANNED.contains(&kind)
}

#[must_use]
pub fn sexcom_allowed(path: &str) -> bool {
    SEXCOM_TAGS.contains(&path)
        && path.split_once('/').is_some_and(|(_, tag)| !SEXCOM_BANNED.contains(&tag))
}

#[must_use]
pub fn allowed_url(provider: Provider, url: &str) -> bool {
    let suffix = match provider {
        Provider::NekosBest => "nekos.best",
        Provider::PurrbotSfw | Provider::PurrbotNsfw => "purrbot.site",
        Provider::Nekobot => "nekobot.xyz",
        Provider::NekosLife => "nekos.life",
        Provider::NsfwHub => "boob.bot",
        Provider::SexCom => "sx.cdn.live",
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
pub fn source_for(
    action: &Action,
    style: Option<Style>,
    attempt: usize,
) -> Option<Source> {
    let style = match style {
        Some(style) => style,
        None => Style::ALL
            .into_iter()
            .filter(|s| action.has_style(*s))
            .choose(&mut rng())?,
    };
    let candidates: Vec<Source> =
        action.sources.iter().filter(|s| s.style == style).copied().collect();
    if action.pool {
        return candidates.choose(&mut rng()).copied();
    }
    candidates.get(attempt.checked_rem(candidates.len())?).copied()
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
