use party::custom_id::{PartyId, TodPick};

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
        PartyId::TriviaAnswer { round, choice: 0 },
        PartyId::TriviaAnswer { round, choice: 3 },
        PartyId::TriviaReveal { round },
        PartyId::TriviaNext { round },
        PartyId::SpinAgain,
        PartyId::PressF { round },
        PartyId::EmoteReport,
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
    assert_eq!(
        PartyId::TriviaAnswer { round: r, choice: 3 }.to_string(),
        "party:trivia:000000001234abcd:3"
    );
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
