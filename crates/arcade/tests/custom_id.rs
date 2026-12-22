use arcade::custom_id::{ArcadeId, HangmanAction, HangmanGame};
use arcade::hangman::ALL_LETTERS;
use arcade::pie::PieKind;

fn round_trip(id: ArcadeId) {
    let text = id.to_string();
    assert!(text.len() <= 100, "{text}");
    assert_eq!(text.parse::<ArcadeId>().ok(), Some(id), "{text}");
}

fn rejects(text: &str) {
    assert!(text.parse::<ArcadeId>().is_err(), "{text}");
}

#[test]
fn pie_round_trips() {
    for kind in [PieKind::Apple, PieKind::Cherry, PieKind::Golden] {
        round_trip(ArcadeId::Pie { kind, spawned: 1 });
        round_trip(ArcadeId::Pie { kind, spawned: i64::MAX });
    }
}

#[test]
fn hangman_round_trips() {
    for action in
        [HangmanAction::GuessLow, HangmanAction::GuessHigh, HangmanAction::Quit]
    {
        for game in [HangmanGame { player: 0, word: 0, guessed: 0 }, HangmanGame {
            player: u64::MAX,
            word: u16::MAX,
            guessed: ALL_LETTERS,
        }] {
            round_trip(ArcadeId::Hangman { game, action });
        }
    }
}

#[test]
fn rejects_malformed_ids() {
    rejects("");
    rejects("party:pie:a:0000000000000001");
    rejects("arcade:pie:a:0000000000000000");
    rejects("arcade:pie:a:000000000000001");
    rejects("arcade:pie:a:00000000000000001");
    rejects("arcade:pie:a:000000000000000A");
    rejects("arcade:pie:x:0000000000000001");
    rejects("arcade:pie:ac:0000000000000001");
    rejects("arcade:pie:a:ffffffffffffffff");

    let player = "0000000000000001";
    rejects(&format!("arcade:hm:{player}:0001:0000000:a:x"));
    rejects(&format!("arcade:hm:{player}:001:0000000:a"));
    rejects(&format!("arcade:hm:{player}:0001:000000:a"));
    rejects(&format!("arcade:hm:{player}:0001:0000000:z"));
    rejects(&format!("arcade:hm:{player}:000A:0000000:a"));
    rejects(&format!("arcade:hm:{player}:0001:4000000:a"));
    rejects(&format!("arcade:hm:{player}:0001:7ffffff:a"));
}

#[test]
fn valid_edge_ids_parse() {
    let player = "0000000000000001";
    assert!(
        format!("arcade:hm:{player}:0001:3ffffff:q").parse::<ArcadeId>().is_ok()
    );
}

#[test]
fn old_leaderboard_buttons_are_gone() {
    rejects("arcade:lb:pie:g:1:n");
    rejects("arcade:lb:scramble:w:10000:m");
}
