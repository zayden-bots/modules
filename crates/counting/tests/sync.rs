use counting::tasks::{base_key, continuation_key, continuation_number};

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
