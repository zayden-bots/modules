use counting::engine::{
    CountState,
    FailReason,
    Judgement,
    RECENT_CAP,
    Rules,
    SaveSource,
    Turn,
    after_fail,
    coins_text,
    expected,
    format_saves,
    is_bypass,
    judge as judge_turn,
    pick_save,
    set_count_target,
};
use counting::error::CountingError;
use counting::sequence::Sequence;
use counting::system::NumberSystem;

fn judge(
    state: &CountState,
    rules: Rules,
    user_id: i64,
    value: i64,
    since_last_secs: Option<i64>,
) -> Judgement {
    judge_turn(state, rules, Turn {
        user_id,
        value,
        since_last_secs,
        lenient: false,
    })
}

fn lenient(
    state: &CountState,
    rules: Rules,
    value: i64,
    since: Option<i64>,
) -> Judgement {
    judge_turn(state, rules, Turn {
        user_id: 1,
        value,
        since_last_secs: since,
        lenient: true,
    })
}

fn state(idx: i64, best: i64, recent: Vec<i64>) -> CountState {
    CountState { idx, current: idx, best, recent, ..CountState::default() }
}

fn feed(state: &CountState, user: i64, value: i64) -> Option<(CountState, bool)> {
    let rules = Rules { consecutive: 0, ..Rules::default() };
    if let Judgement::Correct { next, new_record } =
        judge(state, rules, user, value, None)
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
        judge(&CountState::default(), rules, 7, 1, None)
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
        judge(&CountState::default(), Rules::default(), 7, 5, None),
        Judgement::WrongStart { expected: 1 }
    );
}

#[test]
fn wrong_number_mid_run() {
    assert_eq!(
        judge(&state(3, 3, vec![1]), Rules::default(), 2, 9, None),
        Judgement::Wrong(FailReason::WrongNumber { expected: 4 })
    );
}

#[test]
fn consecutive_rules() {
    let recent = vec![1, 2, 3];
    let s = state(3, 3, recent);
    let rules = |consecutive| Rules { consecutive, ..Rules::default() };
    assert_eq!(
        judge(&s, rules(1), 1, 4, None),
        Judgement::Wrong(FailReason::DoubleCount)
    );
    assert!(matches!(judge(&s, rules(0), 1, 4, None), Judgement::Correct { .. }));
    assert_eq!(
        judge(&s, rules(2), 2, 4, None),
        Judgement::Wrong(FailReason::DoubleCount)
    );
    assert!(matches!(judge(&s, rules(2), 3, 4, None), Judgement::Correct { .. }));
}

#[test]
fn recent_is_truncated() {
    let s = state(10, 10, (100..110).collect());
    let Judgement::Correct { next, .. } = judge(&s, Rules::default(), 1, 11, None)
    else {
        panic!("expected correct");
    };
    assert_eq!(next.recent.len(), RECENT_CAP);
    assert_eq!(next.recent[0], 1);
}

#[test]
fn new_record_needs_positive_previous_best() {
    let rules = Rules::default();
    let passes = judge(&state(5, 5, vec![1]), rules, 2, 6, None);
    assert!(matches!(passes, Judgement::Correct { new_record: true, .. }));
    let below = judge(&state(2, 5, vec![1]), rules, 2, 3, None);
    assert!(matches!(below, Judgement::Correct { new_record: false, .. }));
    let zero_best = judge(&state(0, 0, vec![]), rules, 2, 1, None);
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
        ..CountState::default()
    };
    assert_eq!(after_fail(&s, Rules::default()), CountState {
        best: 9,
        fails: 3,
        ..CountState::default()
    });
}

fn checkpoint_rules(every: i64) -> Rules {
    Rules { consecutive: 0, checkpoint_every: every, ..Rules::default() }
}

#[test]
fn checkpoint_is_saved_on_multiples_and_restored_on_fail() {
    let rules = checkpoint_rules(3);
    let mut s = CountState::default();
    for value in 1..=4 {
        let Judgement::Correct { next, .. } = judge(&s, rules, 1, value, None)
        else {
            panic!("expected correct");
        };
        s = next;
    }
    assert_eq!((s.checkpoint_idx, s.checkpoint_value), (3, 3));
    let after = after_fail(&s, rules);
    assert_eq!((after.idx, after.current), (3, 3));
    assert_eq!(after.fails, 1);
    assert_eq!(after.checkpoint_idx, 3);
    assert_eq!(expected(&after, rules), Some(4));
}

#[test]
fn reset_mode_zeroes_the_run() {
    let s = CountState {
        idx: 5,
        current: 5,
        checkpoint_idx: 3,
        checkpoint_value: 3,
        ..CountState::default()
    };
    let after = after_fail(&s, checkpoint_rules(0));
    assert_eq!((after.idx, after.current), (0, 0));
    assert_eq!((after.checkpoint_idx, after.checkpoint_value), (0, 0));
}

#[test]
fn cooldown_blocks_and_allows() {
    let rules = Rules { cooldown_secs: 10, consecutive: 0, ..Rules::default() };
    let s = state(2, 2, vec![1]);
    assert_eq!(judge(&s, rules, 1, 3, Some(5)), Judgement::Cooldown {
        remaining_secs: 5
    });
    assert!(matches!(judge(&s, rules, 1, 3, Some(10)), Judgement::Correct { .. }));
    assert!(matches!(judge(&s, rules, 1, 3, None), Judgement::Correct { .. }));
}

#[test]
fn cooldown_beats_double_count() {
    let rules = Rules { cooldown_secs: 10, ..Rules::default() };
    let s = state(2, 2, vec![1]);
    assert_eq!(judge(&s, rules, 1, 3, Some(1)), Judgement::Cooldown {
        remaining_secs: 9
    });
}

#[test]
fn primes_rules_expect_the_next_prime() {
    let rules = Rules { sequence: Sequence::Primes, ..Rules::default() };
    let s = CountState { idx: 3, current: 5, ..CountState::default() };
    assert_eq!(expected(&s, rules), Some(7));
}

#[test]
fn bypass_needs_prefix_and_role() {
    assert!(is_bypass("!hello", &[1, 2], &[2]));
    assert!(is_bypass("  !hello", &[2], &[2]));
    assert!(!is_bypass("hello", &[2], &[2]));
    assert!(!is_bypass("!hello", &[3], &[2]));
    assert!(!is_bypass("!hello", &[2], &[]));
}

#[test]
fn roman_run_completes_at_3999() {
    let rules =
        Rules { system: NumberSystem::Roman, consecutive: 0, ..Rules::default() };
    let s =
        CountState { idx: 3998, current: 3998, best: 10, ..CountState::default() };
    let Judgement::Completed { next, reached, .. } = judge(&s, rules, 1, 3999, None)
    else {
        panic!("expected completed");
    };
    assert_eq!(reached, 3999);
    assert_eq!((next.idx, next.current), (0, 0));
    assert_eq!(next.best, 3999);
    assert_eq!(expected(&next, rules), Some(1));
}

#[test]
fn descending_letters_complete_at_one() {
    let rules = Rules {
        system: NumberSystem::Letters,
        sequence: Sequence::Step { start: 3, step: -1 },
        consecutive: 0,
        ..Rules::default()
    };
    let mut s = CountState::default();
    for value in [3, 2] {
        let Judgement::Correct { next, .. } = judge(&s, rules, 1, value, None)
        else {
            panic!("expected correct");
        };
        s = next;
    }
    assert!(matches!(judge(&s, rules, 1, 1, None), Judgement::Completed { .. }));
}

#[test]
fn fibonacci_completes_before_overflow() {
    let rules =
        Rules { sequence: Sequence::Fibonacci, consecutive: 0, ..Rules::default() };
    let (Some(prev), Some(last)) =
        (Sequence::Fibonacci.nth(90), Sequence::Fibonacci.nth(91))
    else {
        panic!("terms exist");
    };
    let s = CountState { idx: 90, current: prev, ..CountState::default() };
    assert!(matches!(judge(&s, rules, 1, last, None), Judgement::Completed {
        reached: 91,
        ..
    }));
}

#[test]
fn lenient_attempts_never_fail() {
    let rules = Rules { cooldown_secs: 10, consecutive: 0, ..Rules::default() };
    let s = state(2, 2, vec![1]);
    assert_eq!(lenient(&s, rules, 99, None), Judgement::Ignored);
    assert!(matches!(lenient(&s, rules, 3, None), Judgement::Correct { .. }));
    assert_eq!(lenient(&s, rules, 99, Some(1)), Judgement::Ignored);
    assert!(matches!(lenient(&s, rules, 3, Some(1)), Judgement::Cooldown { .. }));
}

#[test]
fn stale_checkpoint_is_ignored() {
    let s = CountState {
        idx: 2,
        current: 2,
        checkpoint_idx: 6,
        checkpoint_value: 6,
        ..CountState::default()
    };
    let after = after_fail(&s, checkpoint_rules(3));
    assert_eq!((after.idx, after.current), (0, 0));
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
    let rules = Rules {
        sequence: Sequence::Step { start: 1, step: i64::MAX },
        ..Rules::default()
    };
    assert_eq!(expected(&state(2, 0, vec![]), rules), None);
}

#[test]
fn lenient_double_count_is_ignored() {
    let rules = Rules { consecutive: 1, ..Rules::default() };
    let s = state(2, 2, vec![1]);
    assert_eq!(lenient(&s, rules, 3, None), Judgement::Ignored);
}

#[test]
fn coins_text_groups_thousands() {
    assert_eq!(coins_text(0), "0");
    assert_eq!(coins_text(999), "999");
    assert_eq!(coins_text(1_000), "1,000");
    assert_eq!(coins_text(5_000), "5,000");
    assert_eq!(coins_text(1_234_567), "1,234,567");
    assert_eq!(coins_text(-1_234), "-1,234");
    assert_eq!(coins_text(-12), "-12");
    assert_eq!(coins_text(i64::MIN), "-9,223,372,036,854,775,808");
}

#[test]
fn set_count_target_checks() {
    assert_eq!(
        set_count_target(
            NumberSystem::Decimal,
            Sequence::Step { start: 1, step: 1 },
            50
        )
        .ok(),
        Some(50)
    );
    assert!(matches!(
        set_count_target(NumberSystem::Decimal, Sequence::Squares, 5),
        Err(CountingError::NotInSequence)
    ));
    assert_eq!(
        set_count_target(NumberSystem::Decimal, Sequence::Squares, 25).ok(),
        Some(5)
    );
    assert!(matches!(
        set_count_target(NumberSystem::Decimal, Sequence::Primes, 20_000_000),
        Err(CountingError::CountTooLarge)
    ));
    assert!(matches!(
        set_count_target(
            NumberSystem::Roman,
            Sequence::Step { start: 1, step: 1 },
            4000
        ),
        Err(CountingError::Unrepresentable)
    ));
}
