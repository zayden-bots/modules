use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serenity::all::UserId;

use crate::error::{PartyError, Result};

// splitmix64 finaliser (Steele, Lea & Flood, "Fast Splittable Pseudorandom
// Number Generators", OOPSLA 2014).
const fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

// FNV-1a 64 (http://www.isthe.com/chongo/tech/comp/fnv/). Hand-rolled instead of
// `DefaultHasher` so scores stay stable across Rust releases.
fn fnv1a(parts: &[&[u8]]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for &byte in *part {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    mix(hash)
}

#[must_use]
pub fn ship_score(a: u64, b: u64, day: Date) -> u8 {
    let (lo, hi) = (a.min(b), a.max(b));
    let hash = fnv1a(&[
        &lo.to_le_bytes(),
        &hi.to_le_bytes(),
        &day.year().to_le_bytes(),
        &day.month().to_le_bytes(),
        &day.day().to_le_bytes(),
    ]);
    u8::try_from(hash % 101).unwrap_or(0)
}

#[must_use]
pub fn ship_name(a: &str, b: &str) -> String {
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() {
        return b.to_owned();
    }
    if b.is_empty() {
        return a.to_owned();
    }
    let head = a.chars().count().div_ceil(2);
    let tail = b.chars().count() / 2;
    let skip = b.chars().count() - tail;
    a.chars().take(head).chain(b.chars().skip(skip)).collect()
}

#[must_use]
pub fn rate_score(thing: &str, day: Date) -> u8 {
    let normalised = thing.trim().to_lowercase();
    let hash = fnv1a(&[
        normalised.as_bytes(),
        &day.year().to_le_bytes(),
        &day.month().to_le_bytes(),
        &day.day().to_le_bytes(),
    ]);
    u8::try_from(hash % 11).unwrap_or(0)
}

pub fn parse_choices(input: &str) -> Result<Vec<&str>> {
    let input = input.trim();
    let separator = if input.contains('|') { '|' } else { ',' };
    let items: Vec<&str> = input
        .split(separator)
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .collect();
    if !(2..=20).contains(&items.len())
        || items.iter().any(|item| item.chars().count() > 100)
    {
        return Err(PartyError::InvalidChoices);
    }
    Ok(items)
}

#[must_use]
pub fn reverse(text: &str) -> String {
    text.chars().rev().collect()
}

#[must_use]
#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "{a} and {b} are literal template tokens"
)]
pub fn fill_pair(body: &str, a: &str, b: &str) -> String {
    body.replace("{a}", a).replace("{b}", b)
}

pub fn spin_candidates(
    authors: impl IntoIterator<Item = (u64, bool)>,
    invoker: u64,
) -> Vec<u64> {
    let mut out = Vec::new();
    for (id, is_bot) in authors {
        if !is_bot && id != invoker && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// Who an event's bottle can land on; `None` when too few people are there.
#[must_use]
pub fn event_candidates(attendees: &[UserId], spinner: u64) -> Option<Vec<u64>> {
    if attendees.len() < 2 {
        return None;
    }
    Some(spin_candidates(attendees.iter().map(|user| (user.get(), false)), spinner))
}

#[must_use]
pub fn utc_today() -> Date {
    TimeZone::UTC.to_datetime(Timestamp::now()).date()
}
