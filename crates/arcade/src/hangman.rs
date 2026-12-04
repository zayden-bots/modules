use crate::error::{ArcadeError, Result};

pub const MAX_WRONG: u32 = 6;
pub const ALL_LETTERS: u32 = (1 << 26) - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Playing,
    Won { lives_left: u32 },
    Lost,
}

#[must_use]
pub fn letter_bit(letter: char) -> Option<u32> {
    letter
        .is_ascii_alphabetic()
        .then(|| 1 << (u32::from(letter.to_ascii_lowercase()) - u32::from('a')))
}

#[must_use]
pub fn word_mask(word: &str) -> u32 {
    word.chars().filter_map(letter_bit).fold(0, |mask, bit| mask | bit)
}

#[must_use]
pub fn wrong_count(word: &str, guessed: u32) -> u32 {
    (guessed & !word_mask(word) & ALL_LETTERS).count_ones()
}

#[must_use]
pub fn status(word: &str, guessed: u32) -> Status {
    let wrong = wrong_count(word, guessed);
    if word_mask(word) & !guessed == 0 {
        Status::Won { lives_left: MAX_WRONG.saturating_sub(wrong) }
    } else if wrong >= MAX_WRONG {
        Status::Lost
    } else {
        Status::Playing
    }
}

pub fn guess(word: &str, guessed: u32, letter: char) -> Result<u32> {
    if status(word, guessed) != Status::Playing {
        return Err(ArcadeError::GameOver);
    }
    let bit = letter_bit(letter).ok_or(ArcadeError::NotALetter)?;
    if guessed & bit != 0 {
        return Err(ArcadeError::AlreadyGuessed);
    }
    Ok(guessed | bit)
}

#[must_use]
pub fn masked(word: &str, guessed: u32) -> String {
    word.chars()
        .map(|c| match letter_bit(c) {
            Some(bit) if guessed & bit != 0 => c.to_ascii_uppercase(),
            _ => '_',
        })
        .map(String::from)
        .collect::<Vec<_>>()
        .join(" ")
}

#[must_use]
pub fn wrong_letters(word: &str, guessed: u32) -> String {
    let mask = word_mask(word);
    let wrong: Vec<String> = ('a'..='z')
        .filter(|c| {
            letter_bit(*c).is_some_and(|bit| guessed & bit != 0 && mask & bit == 0)
        })
        .map(|c| c.to_ascii_uppercase().to_string())
        .collect();
    if wrong.is_empty() { "-".to_owned() } else { wrong.join(" ") }
}

#[must_use]
pub fn unguessed(guessed: u32, from: char, to: char) -> Vec<char> {
    (from..=to)
        .filter(|c| letter_bit(*c).is_some_and(|bit| guessed & bit == 0))
        .collect()
}

#[must_use]
pub const fn points(lives_left: u32) -> i32 {
    let lives = if lives_left > MAX_WRONG { MAX_WRONG } else { lives_left };
    1 + lives.cast_signed()
}

#[must_use]
pub const fn gallows(wrong: u32) -> &'static str {
    match wrong {
        0 => "  +---+\n  |   |\n      |\n      |\n      |\n      |\n=========",
        1 => "  +---+\n  |   |\n  O   |\n      |\n      |\n      |\n=========",
        2 => "  +---+\n  |   |\n  O   |\n  |   |\n      |\n      |\n=========",
        3 => "  +---+\n  |   |\n  O   |\n /|   |\n      |\n      |\n=========",
        4 => "  +---+\n  |   |\n  O   |\n /|\\  |\n      |\n      |\n=========",
        5 => "  +---+\n  |   |\n  O   |\n /|\\  |\n /    |\n      |\n=========",
        _ => "  +---+\n  |   |\n  O   |\n /|\\  |\n / \\  |\n      |\n=========",
    }
}
