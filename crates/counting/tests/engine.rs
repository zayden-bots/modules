use counting::engine::{
    CountState,
    FailReason,
    Judgement,
    RECENT_CAP,
    Rules,
    SaveSource,
    after_fail,
    expected,
    format_saves,
    judge,
    pick_save,
};

const fn state(idx: i64, best: i64, recent: Vec<i64>) -> CountState {
    CountState { idx, current: idx, best, fails: 0, recent, record_run: false }
}

fn feed(state: &CountState, user: i64, value: i64) -> Option<(CountState, bool)> {
    let rules = Rules { consecutive: 0, ..Rules::default() };
    if let Judgement::Correct { next, new_record } = judge(state, rules, user, value)
    {
        Some((next, new_record))
    } else {
        None
    }
}

#[test]
fn first_count_is_accepted() {
    let rules = Rules::default();
    let Judgement::Correct { next, new_record } =
        judge(&CountState::default(), rules, 7, 1)
    else {
        panic!("expected correct");
    };
    assert_eq!(next.idx, 1);
    assert_eq!(next.current, 1);
    assert_eq!(next.best, 1);
    assert_eq!(next.recent, vec![7]);
    assert!(!new_record);
}

#[test]
fn wrong_start_at_idx_zero() {
    assert_eq!(
        judge(&CountState::default(), Rules::default(), 7, 5),
        Judgement::WrongStart { expected: 1 }
    );
}

#[test]
fn wrong_number_mid_run() {
    assert_eq!(
        judge(&state(3, 3, vec![1]), Rules::default(), 2, 9),
        Judgement::Wrong(FailReason::WrongNumber { expected: 4 })
    );
}

#[test]
fn consecutive_rules() {
    let recent = vec![1, 2, 3];
    let s = state(3, 3, recent);
    let rules = |consecutive| Rules { consecutive, ..Rules::default() };
    assert_eq!(judge(&s, rules(1), 1, 4), Judgement::Wrong(FailReason::DoubleCount));
    assert!(matches!(judge(&s, rules(0), 1, 4), Judgement::Correct { .. }));
    assert_eq!(judge(&s, rules(2), 2, 4), Judgement::Wrong(FailReason::DoubleCount));
    assert!(matches!(judge(&s, rules(2), 3, 4), Judgement::Correct { .. }));
}

#[test]
fn recent_is_truncated() {
    let s = state(10, 10, (100..110).collect());
    let Judgement::Correct { next, .. } = judge(&s, Rules::default(), 1, 11) else {
        panic!("expected correct");
    };
    assert_eq!(next.recent.len(), RECENT_CAP);
    assert_eq!(next.recent[0], 1);
}

#[test]
fn new_record_needs_positive_previous_best() {
    let rules = Rules::default();
    let passes = judge(&state(5, 5, vec![1]), rules, 2, 6);
    assert!(matches!(passes, Judgement::Correct { new_record: true, .. }));
    let below = judge(&state(2, 5, vec![1]), rules, 2, 3);
    assert!(matches!(below, Judgement::Correct { new_record: false, .. }));
    let zero_best = judge(&state(0, 0, vec![]), rules, 2, 1);
    assert!(matches!(zero_best, Judgement::Correct { new_record: false, .. }));
}

#[test]
fn record_fires_once_per_run() {
    let mut s = CountState { best: 5, ..CountState::default() };
    for value in 1..=5 {
        let Some((next, new_record)) = feed(&s, 1, value) else {
            panic!("expected correct");
        };
        assert!(!new_record, "{value}");
        s = next;
    }
    let Some((s, sixth)) = feed(&s, 1, 6) else {
        panic!("expected correct");
    };
    assert!(sixth);
    let Some((_, seventh)) = feed(&s, 1, 7) else {
        panic!("expected correct");
    };
    assert!(!seventh);
}

#[test]
fn first_run_never_records() {
    let mut s = CountState::default();
    for value in 1..=5 {
        let Some((next, new_record)) = feed(&s, 1, value) else {
            panic!("expected correct");
        };
        assert!(!new_record, "{value}");
        s = next;
    }
}

#[test]
fn after_fail_keeps_best() {
    let s = CountState {
        idx: 4,
        current: 4,
        best: 9,
        fails: 2,
        recent: vec![1],
        record_run: true,
    };
    assert_eq!(after_fail(&s), CountState {
        idx: 0,
        current: 0,
        best: 9,
        fails: 3,
        recent: vec![],
        record_run: false,
    });
}

#[test]
fn save_selection() {
    assert_eq!(pick_save(4, 4, true), Some(SaveSource::Personal));
    assert_eq!(pick_save(3, 4, true), Some(SaveSource::Guild));
    assert_eq!(pick_save(3, 3, true), None);
    assert_eq!(pick_save(3, 4, false), None);
    assert_eq!(pick_save(4, 4, false), Some(SaveSource::Personal));
}

#[test]
fn save_formatting() {
    let cases =
        [(0, "0"), (4, "1"), (5, "1.25"), (6, "1.5"), (7, "1.75"), (12, "3")];
    for (quarters, text) in cases {
        assert_eq!(format_saves(quarters), text);
    }
}

#[test]
fn expected_value() {
    assert_eq!(expected(&state(41, 0, vec![]), Rules::default()), Some(42));
    let rules = Rules { start: 1, step: i64::MAX, consecutive: 1 };
    assert_eq!(expected(&state(2, 0, vec![]), rules), None);
}
