use counting::error::PatternError;
use counting::pattern::Pattern;

#[test]
fn accepts_valid_patterns() {
    let pattern = Pattern::new("^a+b$").ok();
    assert!(pattern.as_ref().is_some_and(|p| p.is_match("aaab")));
    assert!(pattern.as_ref().is_some_and(|p| !p.is_match("ba")));
    assert_eq!(pattern.as_ref().map(Pattern::as_str), Some("^a+b$"));
}

#[test]
fn case_insensitive_and_unicode() {
    assert!(Pattern::new("(?i)nice").is_ok_and(|p| p.is_match("NICE")));
    assert!(Pattern::new(r"\p{L}+").is_ok_and(|p| p.is_match("é")));
}

#[test]
fn rejects_bad_patterns() {
    assert_eq!(Pattern::new("").err(), Some(PatternError::Empty));
    assert_eq!(Pattern::new("  \t").err(), Some(PatternError::Empty));
    assert_eq!(Pattern::new(&"a".repeat(201)).err(), Some(PatternError::TooLong));
    assert!(Pattern::new(&"a".repeat(200)).is_ok());
    assert_eq!(Pattern::new("(").err(), Some(PatternError::Invalid));
    assert_eq!(
        Pattern::new(r"\w{1000}{1000}").err(),
        Some(PatternError::TooComplex)
    );
}

#[test]
fn equality_is_by_source() {
    assert_eq!(Pattern::new("a").ok(), Pattern::new("a").ok());
    assert_ne!(Pattern::new("a").ok(), Pattern::new("b").ok());
}
