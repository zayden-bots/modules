use counting::sync::role_diff;
use counting::tasks::{base_key, continuation_key, continuation_number};

#[test]
fn diff_removes_dropped_and_adds_new() {
    let (remove, add) = role_diff(&[1, 2, 3], &[2, 3, 4, 5]);
    assert_eq!(remove, vec![1]);
    assert_eq!(add, vec![4, 5]);
}

#[test]
fn diff_unchanged_is_empty() {
    let (remove, add) = role_diff(&[1, 2], &[2, 1]);
    assert_eq!((remove, add), (vec![], vec![]));
}

#[test]
fn diff_from_nothing_and_to_nothing() {
    assert_eq!(role_diff(&[], &[7, 8]), (vec![], vec![7, 8]));
    assert_eq!(role_diff(&[7, 8], &[]), (vec![7, 8], vec![]));
    assert_eq!(role_diff(&[], &[]), (vec![], vec![]));
}

#[test]
fn base_key_strips_suffixes() {
    let base = "counting:sync:00000000000000ff:1a2b";
    assert_eq!(base_key(base), base);
    assert_eq!(base_key(&format!("{base}:c2")), base);
    assert_eq!(base_key(&format!("{base}:c2:r1")), base);
    assert_eq!(base_key("short"), "short");
}

#[test]
fn continuation_numbers_chain() {
    let base = "counting:topic:00000000000000ff:7";
    assert_eq!(continuation_number(base), 0);
    assert_eq!(continuation_number(&continuation_key(base, 3)), 3);
    assert_eq!(continuation_number(&format!("{base}:c3:r1")), 3);
    assert_eq!(continuation_number(&format!("{base}:now")), 0);
}
