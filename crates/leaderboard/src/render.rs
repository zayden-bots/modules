use std::borrow::Cow;
use std::fmt::Display;
use std::iter::once;

use contracts::board::MAX_PAGE;
use contracts::{BoardDef, BoardPage, BoardPeriod, BoardQuery, Entry, Place, Unit};
use serenity::all::{Colour, CreateComponent, CreateEmbed, CreateEmbedFooter};
use zayden_core::paginate::{Nav, PAGE_SIZE, nav_row};
use zayden_core::{EmojiCache, FormatNum};

use crate::custom_id::{LbId, LbNav};
use crate::options::{period_label, scope_label};

pub(crate) fn medal(position: u64) -> Cow<'static, str> {
    match position {
        1 => Cow::Borrowed("🥇"),
        2 => Cow::Borrowed("🥈"),
        3 => Cow::Borrowed("🥉"),
        n => Cow::Owned(format!("#{n}")),
    }
}

fn unit_text(unit: Unit, emojis: &EmojiCache) -> String {
    match unit {
        Unit::None => String::new(),
        Unit::Text(text) | Unit::Emoji(text) => format!(" {text}"),
        Unit::AppEmoji(name) => emojis
            .emoji_str(name)
            .map_or_else(|_| String::new(), |emoji| format!(" {emoji}")),
    }
}

fn extras(board: &BoardDef, entry: &Entry) -> String {
    let extras: Vec<_> = board
        .extra
        .iter()
        .zip(&entry.extra)
        .map(|(name, value)| format!("{name} {}", value.format()))
        .collect();
    if extras.is_empty() {
        return String::new();
    }
    format!(" ({})", extras.join(" · "))
}

pub(crate) fn value_text(
    board: &BoardDef,
    entry: &Entry,
    emojis: &EmojiCache,
) -> String {
    let extras = extras(board, entry);
    if let Some(text) = &entry.text {
        return format!("{text}{extras}");
    }
    let unit = unit_text(board.unit, emojis);
    format!("{}{}{extras}{unit}", board.prefix, entry.value.format())
}

/// `labels` holds one text per entry, in the same order.
fn list(
    board: &BoardDef,
    entries: &[Entry],
    labels: &[impl Display],
    first: u64,
    emojis: &EmojiCache,
) -> String {
    let lines: Vec<_> = entries
        .iter()
        .zip(labels)
        .zip(first..)
        .map(|((entry, label), position)| {
            format!(
                "{} {label} — {}{}",
                medal(position),
                value_text(board, entry, emojis),
                if entry.live { " (live)" } else { "" }
            )
        })
        .collect();
    lines.join("\n")
}

fn title(q: &BoardQuery, scope: Option<&str>) -> String {
    let period = (q.period != BoardPeriod::All).then(|| period_label(q.period));
    let parts: Vec<_> = once(q.board.label).chain(scope).chain(period).collect();
    format!("{} {}", q.board.emoji, parts.join(" · "))
}

/// A board that stays in a channel. It says nothing about the time, so a board that
/// did not change gives the same text again.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LiveText {
    pub title: String,
    pub description: String,
}

/// `labels` holds one text per entry, in the same order.
pub fn live(
    q: &BoardQuery,
    entries: &[Entry],
    labels: &[impl Display],
    emojis: &EmojiCache,
) -> LiveText {
    // "This channel" would name the wrong one: the post can be in any channel.
    let (scope, channel) = match q.place {
        Place::Channel { channel, .. } => (None, format!("<#{channel}>\n")),
        Place::Server(_) | Place::Global => {
            (Some(scope_label(q.place.kind())), String::new())
        },
    };
    let mut list = list(q.board, entries, labels, 1, emojis);
    if list.is_empty() {
        q.board.empty.clone_into(&mut list);
    }
    LiveText { title: title(q, scope), description: format!("{channel}{list}") }
}

/// `labels` holds one text per entry, in the same order.
pub fn render(
    q: &BoardQuery,
    page: &BoardPage,
    labels: &[impl Display],
    emojis: &EmojiCache,
) -> (CreateEmbed<'static>, Vec<CreateComponent<'static>>) {
    let board = q.board;
    let first = u64::from(q.page.saturating_sub(1)) * u64::from(PAGE_SIZE) + 1;
    let list = list(board, &page.entries, labels, first, emojis);
    let description = if !list.is_empty() {
        list
    } else if q.page <= 1 {
        board.empty.to_owned()
    } else {
        "Nothing on this page.".to_owned()
    };

    let footer = match (q.place, board.note) {
        (Place::Global, Some(note)) => format!("Page {} · {note}", q.page),
        _ => format!("Page {}", q.page),
    };
    let embed = CreateEmbed::new()
        .title(title(q, Some(scope_label(q.place.kind()))))
        .description(description)
        .footer(CreateEmbedFooter::new(footer))
        .colour(Colour::TEAL);

    let id = |page, nav| {
        LbId { key: board.key, scope: q.place.into(), period: q.period, page, nav }
            .to_string()
    };
    let nav = Nav {
        prev: id(q.page.saturating_sub(1).max(1), LbNav::Prev),
        me: board.ranks_users.then(|| id(q.page, LbNav::Me)),
        next: id(q.page.saturating_add(1).min(MAX_PAGE), LbNav::Next),
        page: q.page,
        has_next: page.has_next && q.page < MAX_PAGE,
    };
    (embed, vec![CreateComponent::ActionRow(nav_row(nav))])
}
