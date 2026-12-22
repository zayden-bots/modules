use jiff::Timestamp;
use punishment::embeds;
use punishment::store::{Outcome, Punishment, Report};

fn punishment(line: &str, done: i32) -> Punishment {
    Punishment {
        id: 1,
        user_id: 7,
        issuer_id: 8,
        reason: Some("r".repeat(300)),
        thread_id: Some(50),
        card_message_id: Some(60),
        due_at: Timestamp::UNIX_EPOCH,
        line: line.to_owned(),
        target: 100,
        done,
    }
}

const fn report(outcome: Outcome, done: i32, pasted: i32) -> Report {
    Report {
        id: 1,
        guild_id: 1,
        user_id: 7,
        issuer_id: 8,
        thread_id: Some(50),
        outcome,
        ended_at: Timestamp::UNIX_EPOCH,
        target: 100,
        done,
        pasted,
    }
}

fn text(embed: &serenity::all::CreateEmbed<'_>) -> String {
    format!("{embed:?}")
}

#[test]
fn the_card_shows_the_next_line_and_progress() {
    let card = text(&embeds::card(&punishment("I will *not*", 41)));

    assert!(card.contains(r"42\\. I will \\*not\\*"), "{card}");
    assert!(card.contains("41 / 100"), "{card}");
    assert!(text(&embeds::card(&punishment("x", 100))).contains(r"100\\. x"));
}

#[test]
fn a_missed_report_gives_the_progress() {
    let missed = text(&embeds::report(&report(Outcome::Missed, 63, 0)));

    assert!(missed.contains("63 of 100"), "{missed}");
    assert!(!missed.contains("pasted"), "{missed}");
    assert!(embeds::sign_off(Outcome::Missed, 63, 100).contains("63 out of 100"));
}

#[test]
fn pasted_lines_are_mentioned_only_when_there_are_some() {
    let finished = text(&embeds::report(&report(Outcome::Completed, 100, 12)));

    assert!(finished.contains("all 100 lines"), "{finished}");
    assert!(finished.contains("12 of them look pasted"), "{finished}");
}
