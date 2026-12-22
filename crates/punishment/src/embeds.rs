use std::fmt::Write;

use serenity::all::{Colour, CreateEmbed};
use zayden_core::{as_u64, escape_markdown};

use crate::store::{Outcome, Punishment, Report};

pub(crate) const WRONG_NUMBER: &str = "🔢";
pub(crate) const WRONG_TEXT: &str = "❌";
pub(crate) const TOO_FAST: &str = "🐢";

const COLOUR: Colour = Colour::new(0x00b0_3060);

pub fn card(punishment: &Punishment) -> CreateEmbed<'static> {
    let Punishment { line, target, done, .. } = punishment;
    let line = escape_markdown(line);
    let next = (done + 1).min(*target);

    let mut embed = CreateEmbed::new()
        .colour(COLOUR)
        .title("Lines")
        .description(format!(
            "Write this **{target}** times, one message each, numbered as you \
             go:\n\n> {next}\\. {line}\n\n\
             {WRONG_NUMBER} wrong number · {WRONG_TEXT} not the line · \
             {TOO_FAST} nobody types that fast"
        ))
        .field("Progress", format!("{done} / {target}"), true)
        .field("Deadline", format!("<t:{}:R>", punishment.due_at.as_second()), true)
        .field("Set by", format!("<@{}>", as_u64(punishment.issuer_id)), true);
    if let Some(reason) = &punishment.reason {
        embed = embed.field("Reason", reason.clone(), false);
    }
    embed
}

pub fn status(punishment: &Punishment) -> CreateEmbed<'static> {
    let place = punishment
        .thread_id
        .map_or_else(String::new, |id| format!(" in <#{}>", as_u64(id)));
    card(punishment).description(format!(
        "<@{}> is writing{place}:\n\n> {}",
        as_u64(punishment.user_id),
        escape_markdown(&punishment.line)
    ))
}

/// The result sent to whoever set the punishment.
pub fn report(report: &Report) -> CreateEmbed<'static> {
    let Report { outcome, done, target, pasted, .. } = report;
    let user = as_u64(report.user_id);

    let (title, mut text) = match outcome {
        Outcome::Completed => {
            ("Lines finished", format!("<@{user}> wrote all {target} lines."))
        },
        Outcome::Missed => (
            "Deadline missed",
            format!("<@{user}> ran out of time at {done} of {target} lines."),
        ),
        Outcome::Cancelled => (
            "Lines called off",
            format!("<@{user}> was let off at {done} of {target} lines."),
        ),
    };
    if *pasted > 0 {
        _ = write!(text, "\n{pasted} of them look pasted.");
    }
    if let Some(thread) = report.thread_id {
        _ = write!(text, "\n\n<#{}>", as_u64(thread));
    }
    CreateEmbed::new().colour(COLOUR).title(title).description(text)
}

/// The last message in the thread.
#[must_use]
pub fn sign_off(outcome: Outcome, done: i32, target: i32) -> String {
    match outcome {
        Outcome::Completed => format!(
            "{done} out of {target}. Look at that, you can behave when you want to."
        ),
        Outcome::Missed => format!(
            "Time's up at {done} out of {target}. I'll let you explain that one \
             yourself."
        ),
        Outcome::Cancelled => {
            format!("Called off at {done} out of {target}. Lucky you.")
        },
    }
}
