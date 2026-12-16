use counting::milestone::milestone;

#[test]
fn named_numbers() {
    assert_eq!(milestone(69), Some("😏"));
    assert_eq!(milestone(420), Some("🌿"));
    assert_eq!(milestone(100), Some("💯"));
    assert_eq!(milestone(777), Some("🎰"));
    assert_eq!(milestone(1337), Some("😎"));
    for value in [1234, 12_345, 123_456, 1_234_567] {
        assert_eq!(milestone(value), Some("🔢"), "{value}");
    }
}

#[test]
fn powers_of_ten() {
    for value in [1000, 10_000, 1_000_000, 1_000_000_000_000] {
        assert_eq!(milestone(value), Some("🎊"), "{value}");
    }
}

#[test]
fn repdigits_and_palindromes() {
    assert_eq!(milestone(111), Some("✨"));
    assert_eq!(milestone(2222), Some("✨"));
    assert_eq!(milestone(7777), Some("✨"));
    assert_eq!(milestone(1001), Some("🪞"));
    assert_eq!(milestone(12_321), Some("🪞"));
}

#[test]
fn ordinary_numbers() {
    for value in [i64::MIN, -111, 0, 1, 12, 99, 1010, 1235] {
        assert_eq!(milestone(value), None, "{value}");
    }
}
