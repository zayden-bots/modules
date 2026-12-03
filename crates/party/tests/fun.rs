use std::collections::BTreeSet;

use jiff::civil::date;
use party::PartyError;
use party::fun::{
    fill_pair,
    parse_choices,
    rate_score,
    reverse,
    ship_name,
    ship_score,
    spin_candidates,
};

#[test]
fn ship_score_properties() {
    let day = date(2026, 1, 2);
    let mut seen = BTreeSet::new();
    for a in 0..20_u64 {
        for b in 0..10_u64 {
            let score = ship_score(a, b, day);
            assert!(score <= 100);
            assert_eq!(score, ship_score(b, a, day));
            assert_eq!(score, ship_score(a, b, day));
            seen.insert(score);
        }
    }
    assert!(seen.len() >= 10);

    let base = ship_score(1, 2, day);
    let varies = (0..30).any(|d| {
        ship_score(1, 2, day.checked_add(jiff::Span::new().days(d)).unwrap()) != base
    });
    assert!(varies);
}

#[test]
fn ship_names() {
    assert_eq!(ship_name("Alice", "Bob"), "Alib");
    assert_eq!(ship_name("", "Bob"), "Bob");
    assert_eq!(ship_name("Al", " "), "Al");
}

#[test]
fn rate_score_normalises() {
    let day = date(2026, 5, 6);
    assert_eq!(rate_score("Pizza", day), rate_score("  pizza ", day));
    assert!(rate_score("anything", day) <= 10);
}

#[test]
fn choices() {
    assert_eq!(parse_choices("a, b").unwrap(), ["a", "b"]);
    assert_eq!(parse_choices("a|b, c").unwrap(), ["a", "b, c"]);
    assert_eq!(parse_choices(" , a, ,b ").unwrap(), ["a", "b"]);
    assert!(matches!(parse_choices("a"), Err(PartyError::InvalidChoices)));
    let many = (0..21).map(|n| n.to_string()).collect::<Vec<_>>().join(",");
    assert!(parse_choices(&many).is_err());
    let long = format!("a,{}", "x".repeat(101));
    assert!(parse_choices(&long).is_err());
}

#[test]
fn spin_filters() {
    let authors =
        [(1, false), (2, true), (3, false), (3, false), (4, false), (5, false)];
    assert_eq!(spin_candidates(authors, 4), vec![1, 3, 5]);
}

#[test]
fn text_helpers() {
    assert_eq!(reverse("abc"), "cba");
    assert_eq!(fill_pair("{a} hugs {b} and {a}", "X", "Y"), "X hugs Y and X");
}
