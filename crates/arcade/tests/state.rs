use arcade::state::{Claims, ScrambleRound, ScrambleStore};
use jiff::{SignedDuration, Timestamp};

fn round(id: u64, deadline_offset_secs: i64) -> ScrambleRound {
    let deadline = Timestamp::now()
        .checked_add(SignedDuration::from_secs(deadline_offset_secs))
        .unwrap_or(Timestamp::MAX);
    ScrambleRound { round: id, word: "word".to_owned(), message_id: None, deadline }
}

#[test]
fn start_refuses_while_a_live_round_exists() {
    let store = ScrambleStore::new();
    assert!(store.start(1, round(10, 60)));
    assert!(!store.start(1, round(11, 60)));
    assert_eq!(store.current(1).map(|r| r.round), Some(10));
    assert!(store.start(2, round(12, 60)));
}

#[test]
fn start_replaces_an_expired_round() {
    let store = ScrambleStore::new();
    assert!(store.start(1, round(10, -5)));
    assert!(store.start(1, round(11, 60)));
    assert_eq!(store.current(1).map(|r| r.round), Some(11));
}

#[test]
fn finish_only_removes_the_matching_round() {
    let store = ScrambleStore::new();
    assert!(store.start(1, round(10, 60)));
    assert!(!store.finish(1, 99));
    assert!(store.current(1).is_some());
    assert!(store.finish(1, 10));
    assert!(!store.finish(1, 10));
    assert!(store.current(1).is_none());
}

#[test]
fn set_message_only_updates_the_matching_round() {
    let store = ScrambleStore::new();
    assert!(store.start(1, round(10, 60)));
    store.set_message(1, 99, 5);
    assert_eq!(store.current(1).and_then(|r| r.message_id), None);
    store.set_message(1, 10, 5);
    assert_eq!(store.current(1).and_then(|r| r.message_id), Some(5));
}

#[test]
fn claim_is_true_once_per_id() {
    let claims = Claims::new();
    assert!(!claims.is_claimed(7));
    assert!(claims.claim(7));
    assert!(!claims.claim(7));
    assert!(claims.is_claimed(7));
    assert!(claims.claim(8));
}
