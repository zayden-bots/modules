use counting::topic::{MAX_TOPIC, topic_text};

#[test]
fn without_goal() {
    assert_eq!(topic_text("12", 40, None, 11), "Next: 12 · Best: #40");
}

#[test]
fn with_goal() {
    assert_eq!(
        topic_text("51", 80, Some(200), 50),
        "Next: 51 · Best: #80 · Goal: count #200 (25%)"
    );
}

#[test]
fn goal_percent_caps_and_starts_at_zero() {
    assert!(topic_text("1", 0, Some(10), 0).ends_with("(0%)"));
    assert!(topic_text("1", 0, Some(10), 25).ends_with("(100%)"));
}

#[test]
fn huge_values_do_not_overflow() {
    assert!(topic_text("x", i64::MAX, Some(i64::MAX), i64::MAX).ends_with("(100%)"));
    assert!(topic_text("x", 0, Some(1), i64::MAX).ends_with("(100%)"));
}

#[test]
fn truncates_long_text() {
    let next = "9".repeat(2000);
    assert_eq!(topic_text(&next, 1, None, 1).chars().count(), MAX_TOPIC);
}
