use std::borrow::Cow;
use std::fmt::Display;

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

/// `labels` holds one text per entry, in the same order.
pub fn render(
    q: &BoardQuery,
    page: &BoardPage,
    labels: &[impl Display],
    emojis: &EmojiCache,
) -> (CreateEmbed<'static>, Vec<CreateComponent<'static>>) {
    let board = q.board;
    let period = match q.period {
        BoardPeriod::All => String::new(),
        BoardPeriod::Week | BoardPeriod::Month => {
            format!(" · {}", period_label(q.period))
        },
    };
    let title = format!(
        "{} {} · {}{period}",
        board.emoji,
        board.label,
        scope_label(q.place.kind())
    );

    let unit = unit_text(board.unit, emojis);
    let first = u64::from(q.page.saturating_sub(1)) * u64::from(PAGE_SIZE) + 1;
    let lines: Vec<_> = page
        .entries
        .iter()
        .zip(labels)
        .zip(first..)
        .map(|((entry, label), position)| {
            format!(
                "{} {label} — {}{}{unit}{}{}",
                medal(position),
                board.prefix,
                entry.value.format(),
                extras(board, entry),
                if entry.live { " (live)" } else { "" }
            )
        })
        .collect();
    let description = if !lines.is_empty() {
        lines.join("\n")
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
        .title(title)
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
