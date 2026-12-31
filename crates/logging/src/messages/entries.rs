use jiff::SignedDuration;
use serenity::all::{Colour, MessageId, UserId};
use zayden_app::logged_messages::Said;
use zayden_app::mod_log::Source;
use zayden_core::as_u64;
use zayden_core::mod_log::{Entry, mention};
use zayden_core::text::{escape_markdown, truncate};

use super::Happened;
use crate::change::{safe, typed};
use crate::queue::{Actor, Item};

const NO_TEXT: &str = "No text";
const TEXT: usize = 3_400;

pub(super) fn deleted(happened: &Happened, id: i64, said: &Said) -> Item {
    let entry = Entry::new("Message deleted").colour(Colour::ORANGE).named(
        "Author",
        said.author,
        &said.name,
    );
    let entry = files(sent(placed(entry, happened), id), said);
    item(happened, Some(said), entry.body(&text(said, TEXT)))
}

pub(super) fn unknown(happened: &Happened, id: i64, window: SignedDuration) -> Item {
    let entry = Entry::new("Message deleted").colour(Colour::ORANGE);
    let hours = window.as_hours();
    let kept = if hours == 24 {
        "24 hours".to_owned()
    } else {
        format!("{} days", hours / 24)
    };
    let entry = sent(placed(entry, happened), id).body(&format!(
        "-# The text isn't known. Zayden keeps it for {kept}, and only for messages \
         sent while this log is on."
    ));
    item(happened, None, entry)
}

pub(super) fn edited(
    happened: &Happened,
    id: i64,
    before: Option<&Said>,
    now: &Said,
) -> Item {
    let entry = Entry::new("Message edited").named("Author", now.author, &now.name);
    let mut entry = placed(entry, happened);
    if let Some(channel) = happened.places.first() {
        let (guild, channel, id) = (happened.guild, as_u64(*channel), as_u64(id));
        let link = format!("https://discord.com/channels/{guild}/{channel}/{id}");
        entry = entry.line("Message", link);
    }
    if let Some(before) = before
        && before.files != now.files
    {
        entry = entry.line("Files before", names(before));
    }
    let entry = files(entry, now);

    let length = |said: &Said| text(said, usize::MAX).chars().count();
    let (long, new_long) = (before.map_or(0, length), length(now));
    // What one doesn't need is for the other.
    let room = |other: usize| (TEXT / 2).max(TEXT.saturating_sub(other));
    let old = before.map_or_else(
        || "-# Not known".to_owned(),
        |before| text(before, room(new_long)),
    );
    let new = text(now, room(long));
    item(
        happened,
        Some(now),
        entry.body(&format!("**Before**\n{old}\n\n**After**\n{new}")),
    )
}

pub(super) fn deleted_together(
    happened: &Happened,
    mut texts: Vec<(i64, Said)>,
    unknown: usize,
) -> Vec<Item> {
    if texts.is_empty() && unknown == 0 {
        return Vec::new();
    }
    texts.sort_unstable_by_key(|(id, _)| *id);
    let count = texts.len() + unknown;
    let mut pages = vec![String::new()];
    for (id, said) in &texts {
        let mut line = format!(
            "<t:{}:T> {} {}: ",
            seconds(*id),
            escape_markdown(&said.name),
            mention(said.author),
        );
        if said.text.is_empty() {
            line.push_str(NO_TEXT);
        } else {
            line.push_str(&typed(&said.text));
        }
        if !said.files.is_empty() {
            line.push_str(&[" (", &names(said), ")"].concat());
        }
        let line = truncate(&line, TEXT, "…");
        match pages.last_mut() {
            Some(page) if page.chars().count() + line.chars().count() < TEXT => {
                page.push_str(&line);
                page.push('\n');
            },
            _ => pages.push(format!("{line}\n")),
        }
    }

    let titles = std::iter::once("Messages deleted together")
        .chain(std::iter::repeat("Messages deleted together, more"));
    pages
        .into_iter()
        .zip(titles)
        .enumerate()
        .map(|(page, (text, title))| {
            let entry = Entry::new(title).colour(Colour::ORANGE);
            let mut entry = placed(entry, happened);
            if page == 0 {
                entry = entry.line("Messages", count.to_string());
                if unknown > 0 {
                    entry = entry.line("Without a known text", unknown.to_string());
                }
            }
            item(happened, None, entry.body(text.trim_end()))
        })
        .collect()
}

fn item(happened: &Happened, said: Option<&Said>, entry: Entry) -> Item {
    Item {
        source: Source::Messages,
        by: said.map(|said| Actor {
            id: UserId::new(as_u64(said.author)),
            bot: Some(said.bot),
        }),
        entry: entry.at(happened.at),
    }
}

fn placed(entry: Entry, happened: &Happened) -> Entry {
    match happened.places.first() {
        Some(channel) => {
            let id = as_u64(*channel);
            entry.line("Channel", format!("<#{id}> (`{id}`)"))
        },
        None => entry,
    }
}

fn sent(entry: Entry, id: i64) -> Entry {
    entry.line("Sent", format!("<t:{}:f>", seconds(id)))
}

fn seconds(message: i64) -> i64 {
    MessageId::new(as_u64(message)).created_at().unix_timestamp()
}

fn files(entry: Entry, said: &Said) -> Entry {
    if said.files.is_empty() { entry } else { entry.line("Files", names(said)) }
}

fn names(said: &Said) -> String {
    if said.files.is_empty() {
        return "none".to_owned();
    }
    typed(&said.files.join(", "))
}

fn text(said: &Said, limit: usize) -> String {
    if said.text.is_empty() {
        return format!("-# {NO_TEXT}");
    }
    truncate(&safe(&said.text), limit, "…")
}
