use party::{PartyError, PromptKind, Rating};

#[test]
fn rating_round_trips() {
    for rating in Rating::ALL {
        assert_eq!(rating.as_str().parse::<Rating>().unwrap(), rating);
        assert_eq!(rating.to_string(), rating.as_str());
    }
}

#[test]
fn kind_round_trips() {
    for kind in PromptKind::ALL {
        assert_eq!(kind.as_str().parse::<PromptKind>().unwrap(), kind);
        assert_eq!(kind.to_string(), kind.as_str());
    }
}

#[test]
fn unknown_values_fail() {
    assert!(matches!(
        "mature".parse::<Rating>(),
        Err(PartyError::UnknownValue { field: "rating", .. })
    ));
    assert!(matches!(
        "riddle".parse::<PromptKind>(),
        Err(PartyError::UnknownValue { field: "kind", .. })
    ));
}
