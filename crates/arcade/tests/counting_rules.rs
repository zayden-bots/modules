use arcade::counting::{CountState, ResetReason, Verdict, judge, parse_count};

#[test]
fn parse_count_rules() {
    assert_eq!(parse_count("1"), Some(1));
    assert_eq!(parse_count(" 42 "), Some(42));
    assert_eq!(parse_count("0"), None);
    assert_eq!(parse_count("007"), None);
    assert_eq!(parse_count("+1"), None);
    assert_eq!(parse_count("1.0"), None);
    assert_eq!(parse_count("12a"), None);
    assert_eq!(parse_count(""), None);
    assert_eq!(parse_count("123456789012345678"), Some(123_456_789_012_345_678));
    assert_eq!(parse_count("1234567890123456789"), None);
}

const fn counted(verdict: Verdict) -> Option<CountState> {
    if let Verdict::Counted { next } = verdict { Some(next) } else { None }
}

#[test]
fn counts_in_sequence() {
    let state = counted(judge(CountState::default(), 10, 1)).unwrap();
    assert_eq!(state, CountState {
        current: 1,
        best: 1,
        last_user_id: Some(10),
        fails: 0
    });
    let state = counted(judge(state, 20, 2)).unwrap();
    let state = counted(judge(state, 10, 3)).unwrap();
    assert_eq!(state.current, 3);
    assert_eq!(state.best, 3);
    assert_eq!(state.last_user_id, Some(10));
}

#[test]
fn wrong_number_resets() {
    let state = CountState { current: 5, best: 9, last_user_id: Some(1), fails: 2 };
    assert_eq!(judge(state, 2, 9), Verdict::Reset {
        next: CountState { current: 0, best: 9, last_user_id: None, fails: 3 },
        reached: 5,
        reason: ResetReason::WrongNumber { expected: 6 },
    });
}

#[test]
fn double_count_resets_even_when_right() {
    let state = CountState { current: 5, best: 5, last_user_id: Some(1), fails: 0 };
    assert_eq!(judge(state, 1, 6), Verdict::Reset {
        next: CountState { current: 0, best: 5, last_user_id: None, fails: 1 },
        reached: 5,
        reason: ResetReason::DoubleCount,
    });
}

#[test]
fn wrong_start_changes_nothing() {
    let state = CountState { current: 0, best: 7, last_user_id: None, fails: 4 };
    assert_eq!(judge(state, 1, 2), Verdict::WrongStart);
    assert_eq!(judge(state, 1, 100), Verdict::WrongStart);
}

#[test]
fn best_is_kept_after_reset() {
    let state = CountState { current: 3, best: 8, last_user_id: Some(2), fails: 0 };
    let Verdict::Reset { next, .. } = judge(state, 1, 50) else {
        panic!("expected Reset");
    };
    assert_eq!(next.best, 8);
    assert_eq!(counted(judge(next, 1, 1)).unwrap().best, 8);
}
