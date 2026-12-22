use levels::level_up_xp;

#[test]
fn level_up_xp_matches_curve() {
    // 3*l^2 + 50*l + 100
    assert_eq!(level_up_xp(0), 100);
    assert_eq!(level_up_xp(1), 153);
    assert_eq!(level_up_xp(2), 212);
    assert_eq!(level_up_xp(5), 425);
    assert_eq!(level_up_xp(10), 900);
}

#[test]
fn level_up_xp_is_strictly_increasing() {
    for level in 0..100 {
        assert!(
            level_up_xp(level) < level_up_xp(level + 1),
            "curve must be strictly increasing at level {level}"
        );
    }
}
