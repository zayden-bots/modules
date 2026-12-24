use rand::seq::SliceRandom;
use zayden_core::answer::fold;

pub const ROUND_SECS: i64 = 60;

pub fn scramble_with<R: rand::Rng + ?Sized>(word: &str, rng: &mut R) -> String {
    let mut letters: Vec<char> = word.chars().collect();
    for _ in 0..10 {
        letters.shuffle(rng);
        if letters.iter().copied().ne(word.chars()) {
            return letters.into_iter().collect();
        }
    }
    if !letters.is_empty() {
        letters.rotate_left(1);
    }
    letters.into_iter().collect()
}

#[must_use]
pub fn normalize_guess(content: &str) -> Option<String> {
    let folded = fold(content.trim());
    let valid = (1..=32).contains(&folded.len())
        && folded.chars().all(|c| c.is_ascii_alphabetic());
    valid.then_some(folded)
}

#[must_use]
pub fn is_solution(target: &str, guess: &str, list: &[String]) -> bool {
    fn sorted(word: &str) -> Vec<char> {
        let mut letters: Vec<char> = word.chars().collect();
        letters.sort_unstable();
        letters
    }
    guess == target
        || (sorted(guess) == sorted(target) && list.iter().any(|w| w == guess))
}

#[must_use]
pub const fn points(len: usize) -> i32 {
    1 + (len >= 6) as i32 + (len >= 8) as i32
}

#[must_use]
pub fn spaced(word: &str) -> String {
    word.chars()
        .map(|c| c.to_ascii_uppercase().to_string())
        .collect::<Vec<_>>()
        .join(" ")
}
