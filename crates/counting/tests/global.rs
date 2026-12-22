use counting::global::GlobalStatus;

#[test]
fn status_flags_take_precedence_over_unlisted() {
    let cases = [
        (false, false, true, GlobalStatus::Ranked),
        (false, false, false, GlobalStatus::Unlisted),
        (true, false, true, GlobalStatus::Solo),
        (true, false, false, GlobalStatus::Solo),
        (false, true, true, GlobalStatus::NoFail),
        (false, true, false, GlobalStatus::NoFail),
        (true, true, true, GlobalStatus::SoloNoFail),
        (true, true, false, GlobalStatus::SoloNoFail),
    ];
    for (solo, no_fail, listed, want) in cases {
        assert_eq!(GlobalStatus::of(solo, no_fail, listed), want);
    }
}

#[test]
fn status_labels() {
    assert_eq!(GlobalStatus::Ranked.label(), "Ranked on global boards");
    assert_eq!(
        GlobalStatus::Solo.label(),
        "Not ranked: solo run (consecutive is 0)"
    );
    assert_eq!(
        GlobalStatus::NoFail.label(),
        "Not ranked: no-fail run (checkpoints or a set count)"
    );
    assert_eq!(GlobalStatus::SoloNoFail.label(), "Not ranked: solo and no-fail run");
    assert_eq!(GlobalStatus::Unlisted.label(), "Hidden from global channel boards");
}
