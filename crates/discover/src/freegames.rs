use std::collections::HashSet;

use contracts::HostCatalog;
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::Value;
use serenity::all::{ButtonStyle, CreateComponent};
use zayden_core::text::{escape_markdown, truncate};
use zayden_core::{button, button_row};

use crate::error::FetchError;
use crate::links::safe_https;

pub const GAMERPOWER_URL: &str =
    "https://www.gamerpower.com/api/giveaways?type=game&sort-by=date";
pub const GAMERPOWER_HOSTS: &[&str] = &["www.gamerpower.com", "gamerpower.com"];
pub const EPIC_URL: &str =
    "https://store-site-backend-static.ak.epicgames.com/freeGamesPromotions";
pub const EPIC_STORE_URL: &str = "https://store.epicgames.com/free-games";
pub const GAMERPOWER_MAX_BODY: usize = 1024 * 1024;
pub const EPIC_MAX_BODY: usize = 2 * 1024 * 1024;
pub const MAX_ITEMS: usize = 100;
pub const SHOWN: usize = 10;
pub const MAX_SEEN: usize = 500;
pub const MAX_EPIC_WINDOWS: usize = 50;

const DESCRIPTION_LIMIT: usize = 4096;
const ATTRIBUTION: &str = "Giveaways from [GamerPower](https://www.gamerpower.com)";
const MORE_RESERVE: usize = 48;
const ROW_BUTTONS: usize = 5;
const HOST_NAME_LIMIT: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    All,
    Steam,
    Epic,
    Gog,
}

impl Store {
    #[must_use]
    pub fn from_choice(s: &str) -> Option<Self> {
        match s {
            "all" => Some(Self::All),
            "steam" => Some(Self::Steam),
            "epic" => Some(Self::Epic),
            "gog" => Some(Self::Gog),
            _ => None,
        }
    }

    #[must_use]
    pub const fn gamerpower_platform(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Steam => Some("steam"),
            Self::Epic => Some("epic-games-store"),
            Self::Gog => Some("gog"),
        }
    }
}

#[must_use]
pub fn gamerpower_url(store: Store) -> String {
    store.gamerpower_platform().map_or_else(
        || GAMERPOWER_URL.to_owned(),
        |platform| format!("{GAMERPOWER_URL}&platform={platform}"),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Giveaway {
    pub id: i64,
    pub title: String,
    pub worth: Option<String>,
    pub platforms: String,
    pub ends: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpicGame {
    pub title: String,
    pub starts: Timestamp,
    pub ends: Timestamp,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpicOffers {
    pub current: Vec<EpicGame>,
    pub upcoming: Vec<EpicGame>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub new: Vec<Giveaway>,
    pub next_seen: Vec<i64>,
}

#[derive(Deserialize)]
struct RawGiveaway {
    id: i64,
    title: String,
    worth: Option<String>,
    platforms: Option<String>,
    end_date: Option<String>,
    open_giveaway_url: Option<String>,
    gamerpower_url: Option<String>,
}

#[must_use]
pub fn clean_text(raw: &str, max_chars: usize) -> String {
    let spaced: String =
        raw.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let collapsed = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    escape_markdown(&truncate(&collapsed, max_chars, "…"))
}

fn clean_worth(worth: Option<String>) -> Option<String> {
    worth.filter(|w| {
        (1..=16).contains(&w.chars().count())
            && w.chars()
                .all(|c| matches!(c, '0'..='9' | '.' | ',' | '$' | '€' | '£'))
            && w.chars().any(|c| c.is_ascii_digit())
    })
}

fn clean_ends(end_date: Option<&str>) -> Option<String> {
    let date = end_date?.get(..10)?;
    date.bytes()
        .enumerate()
        .all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
        .then(|| date.to_owned())
}

fn convert(raw: RawGiveaway) -> Option<Giveaway> {
    if raw.id <= 0 {
        return None;
    }
    let title = clean_text(&raw.title, 100);
    if title.is_empty() {
        return None;
    }
    let url = [raw.open_giveaway_url, raw.gamerpower_url]
        .into_iter()
        .flatten()
        .find_map(|url| safe_https(&url, GAMERPOWER_HOSTS))?;
    Some(Giveaway {
        id: raw.id,
        title,
        worth: clean_worth(raw.worth),
        platforms: clean_text(raw.platforms.as_deref().unwrap_or_default(), 80),
        ends: clean_ends(raw.end_date.as_deref()),
        url,
    })
}

pub fn parse_gamerpower(
    status: u16,
    body: &[u8],
) -> Result<Vec<Giveaway>, FetchError> {
    if status == 201 {
        return Ok(Vec::new());
    }
    let Value::Array(items) = serde_json::from_slice::<Value>(body)? else {
        return Err(FetchError::Shape("expected an array"));
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in items.into_iter().take(MAX_ITEMS) {
        let Some(giveaway) =
            serde_json::from_value::<RawGiveaway>(item).ok().and_then(convert)
        else {
            continue;
        };
        if seen.insert(giveaway.id) {
            out.push(giveaway);
        }
    }
    Ok(out)
}

fn is_free(offer: &Value) -> bool {
    offer
        .pointer("/discountSetting/discountPercentage")
        .and_then(Value::as_f64)
        .is_some_and(|percent| percent.abs() < f64::EPSILON)
}

fn free_windows(list: Option<&Value>) -> Vec<(Timestamp, Timestamp)> {
    let Some(groups) = list.and_then(Value::as_array) else {
        return Vec::new();
    };
    groups
        .iter()
        .filter_map(|group| group.get("promotionalOffers").and_then(Value::as_array))
        .flatten()
        .filter(|offer| is_free(offer))
        .filter_map(|offer| {
            let starts =
                offer.get("startDate")?.as_str()?.parse::<Timestamp>().ok()?;
            let ends = offer.get("endDate")?.as_str()?.parse::<Timestamp>().ok()?;
            Some((starts, ends))
        })
        .collect()
}

pub fn parse_epic(body: &[u8]) -> Result<Vec<EpicGame>, FetchError> {
    let value: Value = serde_json::from_slice(body)?;
    let elements = value
        .pointer("/data/Catalog/searchStore/elements")
        .and_then(Value::as_array)
        .ok_or(FetchError::Shape("epic elements"))?;
    let mut games = Vec::new();
    let mut seen = HashSet::new();
    for element in elements {
        let Some(title) = element
            .get("title")
            .and_then(Value::as_str)
            .map(|title| clean_text(title, 100))
            .filter(|title| !title.is_empty())
        else {
            continue;
        };
        let promotions = element.get("promotions");
        let windows = ["promotionalOffers", "upcomingPromotionalOffers"]
            .into_iter()
            .flat_map(|key| free_windows(promotions.and_then(|p| p.get(key))));
        for (starts, ends) in windows {
            if games.len() >= MAX_EPIC_WINDOWS {
                return Ok(games);
            }
            if seen.insert((title.clone(), starts)) {
                games.push(EpicGame { title: title.clone(), starts, ends });
            }
        }
    }
    Ok(games)
}

#[must_use]
pub fn classify(games: &[EpicGame], now: Timestamp) -> EpicOffers {
    let mut current_titles = HashSet::new();
    let current = games
        .iter()
        .filter(|game| game.starts <= now && now < game.ends)
        .filter(|game| current_titles.insert(game.title.as_str()))
        .take(SHOWN)
        .cloned()
        .collect();

    let mut upcoming: Vec<&EpicGame> =
        games.iter().filter(|game| game.starts > now).collect();
    upcoming.sort_by_key(|game| game.starts);
    let mut upcoming_titles = HashSet::new();
    let upcoming = upcoming
        .into_iter()
        .filter(|game| upcoming_titles.insert(game.title.as_str()))
        .take(SHOWN)
        .cloned()
        .collect();

    EpicOffers { current, upcoming }
}

#[must_use]
pub fn detect_change(seen: &[i64], current: &[Giveaway]) -> Option<Change> {
    let known: HashSet<i64> = seen.iter().copied().collect();
    let new: Vec<Giveaway> =
        current.iter().filter(|g| !known.contains(&g.id)).cloned().collect();
    if new.is_empty() {
        return None;
    }
    let mut included = HashSet::new();
    let next_seen = current
        .iter()
        .map(|g| g.id)
        .chain(seen.iter().copied())
        .filter(|id| included.insert(*id))
        .take(MAX_SEEN)
        .collect();
    Some(Change { new, next_seen })
}

/// The game in a giveaway's title, which reads like `Name (Store) Key Giveaway`.
#[must_use]
pub fn game_name(title: &str) -> String {
    let plain = title.replace('\\', "");
    let mut name = plain.trim();
    for suffix in [" Giveaway", " Key", " Steam"] {
        name = name.strip_suffix(suffix).unwrap_or(name).trim_end();
    }
    if let Some((head, _)) =
        name.strip_suffix(')').and_then(|inner| inner.rsplit_once('('))
    {
        name = head.trim_end();
    }
    name.to_owned()
}

/// A row of order buttons for the listed games that can be hosted.
#[must_use]
pub fn host_buttons(
    items: &[Giveaway],
    catalog: &dyn HostCatalog,
) -> Option<CreateComponent<'static>> {
    let mut seen = HashSet::new();
    let buttons: Vec<_> = items
        .iter()
        .take(SHOWN)
        .filter_map(|item| catalog.find(&game_name(&item.title)))
        .filter(|offer| seen.insert(offer.button_id.clone()))
        .take(ROW_BUTTONS)
        .map(|offer| {
            let label = if items.len() == 1 {
                "Host a server".to_owned()
            } else {
                let name = truncate(&offer.name, HOST_NAME_LIMIT, "…");
                format!("Host a server: {name}")
            };
            button(offer.button_id, label, ButtonStyle::Secondary)
        })
        .collect();
    (!buttons.is_empty()).then(|| button_row(buttons))
}

fn giveaway_line(item: &Giveaway) -> String {
    let mut parts = vec![
        item.worth
            .as_ref()
            .map_or_else(|| "free".to_owned(), |worth| format!("~~{worth}~~ free")),
    ];
    if !item.platforms.is_empty() {
        parts.push(item.platforms.clone());
    }
    if let Some(ends) = &item.ends {
        parts.push(format!("ends {ends}"));
    }
    format!("• **[{}]({})** · {}", item.title, item.url, parts.join(" · "))
}

#[must_use]
pub fn gamerpower_description(items: &[Giveaway], heading: Option<&str>) -> String {
    let mut lines: Vec<String> = Vec::new();
    if let Some(heading) = heading {
        lines.push(format!("**{heading}**"));
    }
    if items.is_empty() {
        lines.push("No free game giveaways right now.".to_owned());
    }
    let mut used = lines.iter().map(|l| utf16_len(l) + 1).sum::<usize>()
        + utf16_len(ATTRIBUTION)
        + 2
        + MORE_RESERVE;
    let shown = push_within_budget(
        &mut lines,
        &mut used,
        items.iter().take(SHOWN).map(giveaway_line),
    );
    let remaining = items.len() - shown;
    if remaining > 0 {
        lines.push(format!("…and {remaining} more on GamerPower."));
    }
    format!("{}\n\n{ATTRIBUTION}", lines.join("\n"))
}

#[must_use]
pub fn epic_description(offers: &EpicOffers, now: Timestamp) -> String {
    let footer = format!("From the [Epic Games Store]({EPIC_STORE_URL})");
    let mut lines = vec!["**Free now**".to_owned()];
    let mut used = utf16_len("**Free now**")
        + utf16_len("**Coming next**")
        + utf16_len(&footer)
        + 4;
    push_within_budget(
        &mut lines,
        &mut used,
        offers.current.iter().filter(|game| game.ends > now).map(|game| {
            format!("• {} · until <t:{}:f>", game.title, game.ends.as_second())
        }),
    );
    if !offers.upcoming.is_empty() {
        lines.push("**Coming next**".to_owned());
        push_within_budget(
            &mut lines,
            &mut used,
            offers.upcoming.iter().map(|game| {
                format!("• {} · from <t:{}:d>", game.title, game.starts.as_second())
            }),
        );
    }
    format!("{}\n\n{footer}", lines.join("\n"))
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn push_within_budget(
    lines: &mut Vec<String>,
    used: &mut usize,
    candidates: impl Iterator<Item = String>,
) -> usize {
    let mut pushed = 0;
    for line in candidates {
        let cost = utf16_len(&line) + 1;
        if *used + cost > DESCRIPTION_LIMIT {
            break;
        }
        *used += cost;
        lines.push(line);
        pushed += 1;
    }
    pushed
}
