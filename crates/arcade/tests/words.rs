use std::collections::HashSet;

use arcade::words::{self, parse_list};

fn check(list: &[String], min_len: usize, max_len: usize, min_distinct: usize) {
    assert!(list.len() >= 200, "only {} words", list.len());
    let unique: HashSet<&String> = list.iter().collect();
    assert_eq!(unique.len(), list.len());
    for word in list {
        assert!((min_len..=max_len).contains(&word.len()), "{word}");
        assert!(word.chars().all(|c| c.is_ascii_lowercase()), "{word}");
        assert!(
            word.chars().collect::<HashSet<_>>().len() >= min_distinct,
            "{word}"
        );
    }
}

#[test]
fn hangman_list_is_valid() {
    check(words::hangman(), 4, 12, 1);
    let raw: Vec<String> =
        serde_json::from_str(include_str!("../seed/hangman.json")).unwrap();
    assert_eq!(raw.len(), words::hangman().len());
}

#[test]
fn scramble_list_is_valid() {
    check(words::scramble(), 4, 9, 2);
    let raw: Vec<String> =
        serde_json::from_str(include_str!("../seed/scramble.json")).unwrap();
    assert_eq!(raw.len(), words::scramble().len());
}

#[test]
fn parse_list_drops_bad_entries_and_dedups() {
    let json = r#"["apple", "Apple", "app", "apple", "aaaa", "cafés", "pear1",
        "waytoolongword", "pear"]"#;
    assert_eq!(parse_list(json, 4, 9, 1), ["apple", "aaaa", "pear"]);
    assert_eq!(parse_list(json, 4, 9, 2), ["apple", "pear"]);
}

#[test]
fn parse_list_survives_bad_json() {
    assert_eq!(parse_list("not json", 4, 9, 1), Vec::<String>::new());
    assert_eq!(parse_list("{\"a\": 1}", 4, 9, 1), Vec::<String>::new());
}
