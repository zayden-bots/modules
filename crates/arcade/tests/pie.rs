use arcade::pie::{PIE_TTL_SECS, PieKind, is_cold, should_spawn};

#[test]
fn roll_boundaries() {
    assert_eq!(PieKind::from_roll(0), PieKind::Apple);
    assert_eq!(PieKind::from_roll(69), PieKind::Apple);
    assert_eq!(PieKind::from_roll(70), PieKind::Cherry);
    assert_eq!(PieKind::from_roll(94), PieKind::Cherry);
    assert_eq!(PieKind::from_roll(95), PieKind::Golden);
    assert_eq!(PieKind::from_roll(99), PieKind::Golden);
}

#[test]
fn spawn_rate_boundaries() {
    for roll in 0..100 {
        assert!(!should_spawn(0, roll));
        assert!(should_spawn(100, roll));
    }
    assert!(should_spawn(5, 4));
    assert!(!should_spawn(5, 5));
    assert!(!should_spawn(-3, 0));
}

#[test]
fn coldness() {
    assert!(!is_cold(1000, 1000));
    assert!(!is_cold(1000, 1000 + PIE_TTL_SECS));
    assert!(is_cold(1000, 1001 + PIE_TTL_SECS));
    assert!(!is_cold(2000, 1000));
}

#[test]
fn codes_round_trip() {
    for kind in [PieKind::Apple, PieKind::Cherry, PieKind::Golden] {
        assert_eq!(PieKind::from_code(kind.code()), Some(kind));
    }
    assert_eq!(PieKind::from_code('x'), None);
    assert_eq!(PieKind::Apple.points(), 1);
    assert_eq!(PieKind::Cherry.points(), 2);
    assert_eq!(PieKind::Golden.points(), 5);
}
