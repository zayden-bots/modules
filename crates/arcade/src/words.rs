use std::collections::HashSet;
use std::sync::LazyLock;

pub const MAX_WORDS: usize = 65_535;

static HANGMAN: LazyLock<Vec<String>> =
    LazyLock::new(|| parse_list(include_str!("../seed/hangman.json"), 4, 12, 1));
static SCRAMBLE: LazyLock<Vec<String>> =
    LazyLock::new(|| parse_list(include_str!("../seed/scramble.json"), 4, 9, 2));

#[must_use]
pub fn hangman() -> &'static [String] {
    &HANGMAN
}

#[must_use]
pub fn scramble() -> &'static [String] {
    &SCRAMBLE
}

#[must_use]
pub fn parse_list(
    json: &str,
    min_len: usize,
    max_len: usize,
    min_distinct: usize,
) -> Vec<String> {
    let words: Vec<String> = match serde_json::from_str(json) {
        Ok(words) => words,
        Err(error) => {
            tracing::error!(?error, "arcade word list is not valid JSON");
            return Vec::new();
        },
    };

    let mut seen = HashSet::new();
    let mut dropped = 0_usize;
    let mut kept = Vec::new();
    for word in words {
        let valid = (min_len..=max_len).contains(&word.chars().count())
            && word.chars().all(|c| c.is_ascii_lowercase())
            && word.chars().collect::<HashSet<_>>().len() >= min_distinct;
        if !valid {
            continue;
        }
        if seen.insert(word.clone()) {
            kept.push(word);
        } else {
            dropped += 1;
        }
    }
    if dropped > 0 {
        tracing::warn!(dropped, "arcade word list had duplicate words");
    }
    kept.truncate(MAX_WORDS);
    kept
}
