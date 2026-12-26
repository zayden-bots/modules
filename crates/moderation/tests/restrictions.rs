use jiff::Timestamp;
use moderation::REASON_MAX_CHARS;
use moderation::restrictions::{list, notice};
use zayden_app::restrictions::{Action, Restriction};
use zayden_core::limits::embed::DESCRIPTION as MAX_DESCRIPTION;

const UNTIL: Timestamp = Timestamp::constant(1_800_000_000, 0);

#[test]
fn a_notice_says_what_where_how_long_and_why() {
    assert_eq!(
        notice("You", "Home", Action::Xp, Some(UNTIL), Some("spam")),
        "You can't earn XP in Home until <t:1800000000:f>.\n**Reason:** spam"
    );
    assert_eq!(
        notice("<@7>", "this server", Action::Suggestion, None, None),
        "<@7> can't make suggestions in this server until a moderator lifts it."
    );
}

#[test]
fn a_full_list_fits_an_embed() {
    let restriction = |action| Restriction {
        action,
        by: i64::MAX,
        reason: Some("é".repeat(usize::from(REASON_MAX_CHARS))),
        until: Some(UNTIL),
    };
    let text = list(&Action::ALL.map(restriction));

    assert!(text.chars().count() <= MAX_DESCRIPTION, "{}", text.len());
    assert!(text.starts_with(
        "**Sending and receiving coins** until <t:1800000000:f>, by <@"
    ));
    assert_eq!(text.split("\n\n").count(), Action::ALL.len());
}
