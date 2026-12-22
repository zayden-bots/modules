use std::time::Duration;

use punishment::PunishmentError;
use punishment::lines::{Verdict, judge, typing_floor, validate_line};

const LINE: &str = "I will not misbehave";
const SLOW: Duration = Duration::from_secs(60);

fn at_line_three(text: &str) -> Verdict {
    judge(LINE, 3, text, SLOW)
}

#[test]
fn a_numbered_line_counts_with_any_usual_separator() {
    for text in [
        "3. I will not misbehave",
        "3) I will not misbehave",
        "3: I will not misbehave",
        "3 - I will not misbehave",
        "3 I will not misbehave",
        "  3.I will  not misbehave ",
    ] {
        assert_eq!(at_line_three(text), Verdict::Counted, "{text}");
    }
}

#[test]
fn what_a_phone_keyboard_changes_is_forgiven() {
    let line = "I'll behave - \"promise\"";
    for text in [
        "1. i\u{2019}ll behave \u{2014} \u{201c}Promise\u{201d}",
        "1. I'll behave - \"promise\".",
        "1. I'LL BEHAVE - \"PROMISE\"!",
    ] {
        assert_eq!(judge(line, 1, text, SLOW), Verdict::Counted, "{text}");
    }
}

#[test]
fn characters_nobody_can_see_do_not_matter() {
    let line = "I\u{200b} will \u{200b} behave\u{feff}";
    assert_eq!(judge(line, 1, "1. I will behave", SLOW), Verdict::Counted);

    let typed = "1. I will\u{200b} behave";
    assert_eq!(judge("I will behave", 1, typed, SLOW), Verdict::Counted);
}

#[test]
fn a_typo_is_not_the_line() {
    assert_eq!(at_line_three("3. I will not misbehav"), Verdict::WrongText);
    assert_eq!(at_line_three("3. I will misbehave"), Verdict::WrongText);
    assert_eq!(at_line_three("3."), Verdict::WrongText);
}

#[test]
fn numbers_must_go_up_one_at_a_time() {
    for text in ["2. I will not misbehave", "4. I will not misbehave", LINE] {
        assert_eq!(at_line_three(text), Verdict::WrongNumber, "{text}");
    }
}

#[test]
fn several_lines_in_one_message_do_not_count() {
    let text = "3. I will not misbehave\n4. I will not misbehave";
    assert_eq!(at_line_three(text), Verdict::WrongText);
}

#[test]
fn other_messages_are_chat() {
    for text in ["my hands hurt", "", "please?", "99999999999999999999 sorry"] {
        assert_eq!(at_line_three(text), Verdict::Chat, "{text}");
    }
}

#[test]
fn a_line_that_starts_with_a_number_still_works() {
    let line = "10 out of 10 brats end up here";
    assert_eq!(judge(line, 2, &format!("2. {line}"), SLOW), Verdict::Counted);
    assert_eq!(judge(line, 2, &format!("2 {line}"), SLOW), Verdict::Counted);
    assert_eq!(judge(line, 2, line, SLOW), Verdict::WrongText);
}

#[test]
fn a_line_sent_sooner_than_it_can_be_typed_is_too_fast() {
    let text = "3. I will not misbehave";
    let floor = typing_floor(text);
    assert_eq!(floor, Duration::from_millis(1916));

    let just_under = floor.checked_sub(Duration::from_millis(1)).unwrap();
    assert_eq!(judge(LINE, 3, text, just_under), Verdict::TooFast);
    assert_eq!(judge(LINE, 3, text, floor), Verdict::Counted);
}

#[test]
fn a_line_is_tidied_and_checked() {
    assert_eq!(validate_line("  I will \n not ").unwrap(), "I will not");
    assert_eq!(validate_line(&"a".repeat(200)).unwrap().len(), 200);

    assert!(matches!(
        validate_line(&"a".repeat(201)),
        Err(PunishmentError::LineTooLong)
    ));
    for empty in ["", "   ", "...", "?!", "\u{200b}", "\u{feff} \u{200d}"] {
        assert!(
            matches!(validate_line(empty), Err(PunishmentError::EmptyLine)),
            "{empty}"
        );
    }
    for pings in
        ["sorry <@1>", "hi @Everyone", "@here", "https://a.b", "discord.gg/x"]
    {
        assert!(
            matches!(validate_line(pings), Err(PunishmentError::LineHasMention)),
            "{pings}"
        );
    }
}
