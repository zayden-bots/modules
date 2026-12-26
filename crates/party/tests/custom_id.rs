use party::custom_id::{PartyId, TodPick};
use zayden_core::{Guard, StaffLevel};

fn all(round: u64) -> Vec<PartyId> {
    vec![
        PartyId::Tod(TodPick::Truth),
        PartyId::Tod(TodPick::Dare),
        PartyId::TodRandom,
        PartyId::TodSkip(TodPick::Truth),
        PartyId::TodSkip(TodPick::Dare),
        PartyId::Nhie { round, have: true },
        PartyId::Nhie { round, have: false },
        PartyId::NhieNext,
        PartyId::Wyr { round, option: 0 },
        PartyId::Wyr { round, option: 1 },
        PartyId::WyrNext,
        PartyId::MostLikelyJoin { round },
        PartyId::MostLikelyStart { round },
        PartyId::MostLikelyVote { round },
        PartyId::SpinAgain,
        PartyId::PressF { round },
        PartyId::EmoteReport,
    ]
}

fn trivia(round: i64) -> Vec<PartyId> {
    vec![
        PartyId::TriviaAnswer { round, choice: 0 },
        PartyId::TriviaAnswer { round, choice: 3 },
        PartyId::TriviaOpen { round },
        PartyId::TriviaReveal { round },
        PartyId::TriviaNext { round },
        PartyId::TriviaMark { round, user: round, correct: true },
        PartyId::TriviaMark { round, user: i64::MAX, correct: false },
        PartyId::TriviaAnswerModal { round },
        PartyId::TriviaAddModal,
    ]
}

#[test]
fn every_variant_round_trips() {
    for round in [0, u64::MAX, 0x1234_abcd] {
        for id in all(round) {
            let text = id.to_string();
            assert!(text.starts_with(party::custom_id::PREFIX));
            assert_eq!(text.parse::<PartyId>().unwrap(), id, "{text}");
        }
    }
    for round in [0, i64::MAX, 0x1234_abcd, 1] {
        for id in trivia(round) {
            let text = id.to_string();
            assert!(text.starts_with(party::custom_id::PREFIX));
            assert_eq!(text.parse::<PartyId>().unwrap(), id, "{text}");
        }
    }
}

#[test]
fn exact_strings() {
    let r = 0x1234_abcd;
    assert_eq!(PartyId::Tod(TodPick::Truth).to_string(), "party:tod:truth");
    assert_eq!(PartyId::TodSkip(TodPick::Dare).to_string(), "party:tod:skip:dare");
    assert_eq!(
        PartyId::Nhie { round: r, have: false }.to_string(),
        "party:nhie:000000001234abcd:never"
    );
    assert_eq!(
        PartyId::Wyr { round: r, option: 1 }.to_string(),
        "party:wyr:000000001234abcd:b"
    );
    let r = 0x1234_abcd_i64;
    assert_eq!(
        PartyId::TriviaAnswer { round: r, choice: 3 }.to_string(),
        "party:trivia:000000001234abcd:3"
    );
    assert_eq!(
        PartyId::TriviaMark { round: r, user: 1, correct: false }.to_string(),
        "party:trivia:000000001234abcd:mark:0000000000000001:i"
    );
    assert_eq!(
        PartyId::TriviaAnswerModal { round: r }.to_string(),
        "party:trivia:000000001234abcd:answer"
    );
    assert_eq!(PartyId::TriviaAddModal.to_string(), "party:triviaadd");
    let r = 0x1234_abcd;
    assert_eq!(PartyId::PressF { round: r }.to_string(), "party:f:000000001234abcd");
    assert_eq!(PartyId::EmoteReport.to_string(), "party:emote:report");
}

#[test]
fn rejects_malformed() {
    let r = "000000001234abcd";
    let bad = [
        String::new(),
        "party:".to_owned(),
        "ttt_accept".to_owned(),
        "party:tod:maybe".to_owned(),
        format!("party:nhie:{r}:have:x"),
        format!("party:wyr:{r}:c"),
        format!("party:trivia:{r}:4"),
        format!("party:trivia:{r}:mark:{r}:x"),
        format!("party:trivia:{r}:mark:{r}"),
        format!("party:trivia:{r}:mark:0000:c"),
        "party:triviacustom:+30".to_owned(),
        "party:triviacustom:x".to_owned(),
        "party:triviaadd:1".to_owned(),
        "party:nhie:000000001234abc:have".to_owned(),
        "party:nhie:000000001234abcde:have".to_owned(),
        "party:nhie:000000001234ABCD:have".to_owned(),
        format!("party:f:{r}:extra"),
        "party:unknown:next".to_owned(),
    ];
    for input in bad {
        assert!(input.parse::<PartyId>().is_err(), "{input}");
    }
}

#[test]
fn old_leaderboard_buttons_are_gone() {
    for input in ["party:triviaboard:week:2", "party:triviaboard:all:0"] {
        assert!(input.parse::<PartyId>().is_err(), "{input}");
    }
}

#[test]
fn only_staff_mark_answers_and_add_questions() {
    let manager = Guard::Staff(StaffLevel::Manager);
    let round = 1;

    for correct in [true, false] {
        let mark = PartyId::TriviaMark { round, user: 2, correct };
        assert_eq!(mark.guard(), manager);
    }
    assert_eq!(PartyId::TriviaAddModal.guard(), manager);
}

#[test]
fn hosts_are_checked_by_the_handler() {
    for id in [
        PartyId::MostLikelyStart { round: 1 },
        PartyId::TriviaReveal { round: 1 },
        PartyId::TriviaNext { round: 1 },
    ] {
        assert_eq!(id.guard(), Guard::InHandler, "{id}");
    }
}
