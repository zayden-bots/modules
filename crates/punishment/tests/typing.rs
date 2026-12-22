use std::time::{Duration, Instant};

use punishment::typing::{TypingTracker, looks_pasted};

const TEXT: &str = "3. I will not misbehave";

#[test]
fn the_gap_runs_from_the_first_typing_event() {
    let tracker = TypingTracker::new();
    let start = Instant::now();
    tracker.start(1, 2, start);
    tracker.start(1, 2, start + Duration::from_secs(10));

    let gap = tracker.take(1, 2, start + Duration::from_secs(12));

    assert_eq!(gap, Some(Duration::from_secs(12)));
}

#[test]
fn each_message_uses_up_its_typing_event() {
    let tracker = TypingTracker::new();
    let start = Instant::now();
    tracker.start(1, 2, start);

    assert!(tracker.take(1, 3, start).is_none());
    assert!(tracker.take(9, 2, start).is_none());
    assert!(tracker.take(1, 2, start).is_some());
    assert!(tracker.take(1, 2, start).is_none());
}

#[test]
fn only_a_gap_far_too_short_to_type_in_looks_pasted() {
    assert!(looks_pasted(TEXT, Some(Duration::from_millis(300))));
    assert!(!looks_pasted(TEXT, Some(Duration::from_secs(1))));
    assert!(!looks_pasted(TEXT, Some(Duration::from_secs(6))));
}

#[test]
fn no_typing_event_is_not_held_against_anyone() {
    assert!(!looks_pasted(TEXT, None));
}
