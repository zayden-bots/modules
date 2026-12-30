use std::fmt::Write;

use jiff::Timestamp;
use serenity::all::Colour;
use zayden_app::restrictions::{Action, Restriction};
use zayden_core::mod_log::Entry;

#[must_use]
pub const fn label(action: Action) -> &'static str {
    match action {
        Action::Transfer => "Sending and receiving coins",
        Action::Xp => "Earning XP",
        Action::Leaderboard => "Leaderboards",
        Action::Suggestion => "Suggestions",
        Action::Trade => "Marketplace",
    }
}

const fn lost(action: Action) -> &'static str {
    match action {
        Action::Transfer => {
            "send or receive coins, or play tic-tac-toe for them against others"
        },
        Action::Xp => "earn XP",
        Action::Leaderboard => "be named on leaderboards or win them",
        Action::Suggestion => "make suggestions",
        Action::Trade => "post, show interest or confirm trades in the marketplace",
    }
}

fn until_text(until: Option<Timestamp>) -> String {
    until.map_or_else(
        || "until a moderator lifts it".to_owned(),
        |until| format!("until <t:{}:f>", until.as_second()),
    )
}

#[must_use]
pub fn notice(
    who: &str,
    server: &str,
    action: Action,
    until: Option<Timestamp>,
    reason: Option<&str>,
) -> String {
    let mut text =
        format!("{who} can't {} in {server} {}.", lost(action), until_text(until));
    if let Some(reason) = reason {
        let _ = write!(text, "\n**Reason:** {reason}");
    }
    text
}

#[must_use]
pub fn restricted_entry(
    member: (i64, &str),
    by: i64,
    action: Action,
    until: Option<Timestamp>,
    reason: Option<&str>,
) -> Entry {
    let (id, name) = member;
    Entry::new("Member restricted")
        .colour(Colour::GOLD)
        .named("Member", id, name)
        .member("Moderator", by)
        .line("From", label(action))
        .line("Lasts", until_text(until))
        .quote(reason.unwrap_or(crate::NO_REASON))
}

#[must_use]
pub fn lifted_entry(member: (i64, &str), by: i64, action: Action) -> Entry {
    let (id, name) = member;
    Entry::new("Restriction lifted")
        .named("Member", id, name)
        .member("Moderator", by)
        .line("From", label(action))
}

#[must_use]
pub fn list(restrictions: &[Restriction]) -> String {
    let lines: Vec<_> = restrictions
        .iter()
        .map(|restriction| {
            format!(
                "**{}** {}, by <@{}>\n{}",
                label(restriction.action),
                until_text(restriction.until),
                restriction.by,
                restriction.reason.as_deref().unwrap_or(crate::NO_REASON)
            )
        })
        .collect();
    lines.join("\n\n")
}
