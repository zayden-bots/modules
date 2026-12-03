use party::seed::{self, SeedFile};
use party::{PartyError, PromptKind, Rating};

fn parse(kind: PromptKind, json: &'static str) -> party::Result<Vec<seed::SeedRow>> {
    seed::parse_file(&SeedFile {
        rating: Rating::Teen,
        kind,
        path: "teen/test.json",
        json,
    })
}

#[test]
fn valid_file_parses() {
    let rows =
        parse(PromptKind::Truth, r#"[{"key":"a-1_b","body":" hi "}]"#).unwrap();
    assert_eq!(rows[0].seed_key, "teen:truth:a-1_b");
    assert_eq!(rows[0].body, "hi");
}

#[test]
fn duplicate_key_fails() {
    let result = parse(
        PromptKind::Truth,
        r#"[{"key":"a","body":"x"},{"key":"a","body":"y"}]"#,
    );
    assert!(matches!(result, Err(PartyError::Seed { .. })));
}

#[test]
fn bad_key_fails() {
    let result = parse(PromptKind::Truth, r#"[{"key":"A b","body":"x"}]"#);
    assert!(matches!(result, Err(PartyError::Seed { .. })));
}

#[test]
fn trivia_answer_out_of_range_fails() {
    let result = parse(
        PromptKind::Trivia,
        r#"[{"key":"a","body":"q","choices":["x","y"],"answer":2}]"#,
    );
    assert!(matches!(result, Err(PartyError::Seed { .. })));
}

#[test]
fn unknown_field_fails() {
    let result = parse(PromptKind::Truth, r#"[{"key":"a","body":"x","extra":1}]"#);
    assert!(matches!(result, Err(PartyError::Seed { .. })));
}
