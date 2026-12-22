use std::time::Duration;

use crate::error::{PunishmentError, Result};

pub const MAX_LINE_CHARS: u16 = 200;
pub const MAX_TIMES: i32 = 500;
pub const MAX_HOURS: i32 = 720;

/// Faster than nearly anyone types, so only pasting is slowed down.
const CHARS_PER_SEC: u64 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Not an attempt at a line.
    Chat,
    Counted,
    WrongNumber,
    WrongText,
    TooFast,
}

/// `since` is the time since the last counted line, or since the start.
#[must_use]
pub fn judge(line: &str, next: i32, text: &str, since: Duration) -> Verdict {
    let wanted = normalise(line);
    let Some((number, rest)) = split_number(text) else {
        return if normalise(text) == wanted {
            Verdict::WrongNumber
        } else {
            Verdict::Chat
        };
    };

    if normalise(rest) != wanted {
        Verdict::WrongText
    } else if number != next {
        Verdict::WrongNumber
    } else if since < typing_floor(text) {
        Verdict::TooFast
    } else {
        Verdict::Counted
    }
}

/// The least time `text` could plausibly take to type.
#[must_use]
pub fn typing_floor(text: &str) -> Duration {
    let chars = u64::try_from(text.trim().chars().count()).unwrap_or(u64::MAX);
    Duration::from_millis(chars.saturating_mul(1000) / CHARS_PER_SEC)
}

pub fn validate_line(input: &str) -> Result<String> {
    let line = input.split_whitespace().collect::<Vec<_>>().join(" ");

    if normalise(&line).is_empty() {
        return Err(PunishmentError::EmptyLine);
    }
    if line.chars().count() > usize::from(MAX_LINE_CHARS) {
        return Err(PunishmentError::LineTooLong);
    }
    let lower = line.to_lowercase();
    if ["<@", "<#", "@everyone", "@here", "://", "discord.gg/"]
        .iter()
        .any(|banned| lower.contains(banned))
    {
        return Err(PunishmentError::LineHasMention);
    }
    Ok(line)
}

/// `"12. text"`, `"12) text"`, `"12: text"`, `"12 - text"` and `"12 text"`.
fn split_number(text: &str) -> Option<(i32, &str)> {
    let text = text.trim_start();
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let number = text.strip_suffix(rest)?.parse().ok()?;
    let rest = rest.trim_start();
    Some((number, rest.strip_prefix(['.', ')', ':', '-']).unwrap_or(rest)))
}

/// Drops what phone keyboards change on their own: case, curly quotes, long
/// dashes, spacing and closing punctuation. Also drops what nobody can see.
fn normalise(text: &str) -> String {
    let text = text.replace(is_invisible, "");
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        for c in word.chars() {
            match c {
                '\u{2018}' | '\u{2019}' | '\u{02bc}' => out.push('\''),
                '\u{201c}' | '\u{201d}' => out.push('"'),
                '\u{2013}' | '\u{2014}' => out.push('-'),
                '\u{2026}' => out.push_str("..."),
                _ => out.extend(c.to_lowercase()),
            }
        }
    }
    let kept = out.trim_end_matches(['.', '!', '?', ',', ';', ':', ' ']).len();
    out.truncate(kept);
    out
}

/// Soft hyphens, zero-width characters, text direction marks and the variation
/// selectors that emoji keyboards disagree on.
const fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
    )
}
