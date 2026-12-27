use std::fmt::Write;

use jiff::Timestamp;
use zayden_app::restrictions::{Action, Restriction};

/// The action in lists and in the command's choices.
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

/// Goes after "can't".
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

/// `who` is "You" or a mention.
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

/// One paragraph for each restriction.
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
