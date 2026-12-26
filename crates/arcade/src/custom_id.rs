use std::fmt;
use std::str::FromStr;

use zayden_core::Guard;

use crate::error::ArcadeError;
use crate::hangman::ALL_LETTERS;
use crate::pie::PieKind;

pub const PREFIX: &str = "arcade:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HangmanAction {
    GuessLow,
    GuessHigh,
    Quit,
}

impl HangmanAction {
    const fn as_str(self) -> &'static str {
        match self {
            Self::GuessLow => "a",
            Self::GuessHigh => "b",
            Self::Quit => "q",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HangmanGame {
    pub player: u64,
    pub word: u16,
    pub guessed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcadeId {
    Pie { kind: PieKind, spawned: i64 },
    Hangman { game: HangmanGame, action: HangmanAction },
}

impl ArcadeId {
    #[must_use]
    pub const fn guard(self) -> Guard {
        match self {
            Self::Pie { .. } => Guard::Anyone,
            Self::Hangman { .. } => Guard::InHandler,
        }
    }
}

impl fmt::Display for ArcadeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Pie { kind, spawned } => {
                write!(f, "arcade:pie:{}:{spawned:016x}", kind.code())
            },
            Self::Hangman { game, action } => write!(
                f,
                "arcade:hm:{:016x}:{:04x}:{:07x}:{}",
                game.player,
                game.word,
                game.guessed,
                action.as_str()
            ),
        }
    }
}

fn parse_hex(s: &str, width: usize) -> Option<u64> {
    let valid = s.len() == width
        && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if valid { u64::from_str_radix(s, 16).ok() } else { None }
}

fn parse_parts(parts: &[&str]) -> Option<ArcadeId> {
    match parts {
        ["arcade", "pie", code, spawned] => {
            let mut chars = code.chars();
            let kind = PieKind::from_code(chars.next()?)?;
            if chars.next().is_some() {
                return None;
            }
            let spawned = i64::try_from(parse_hex(spawned, 16)?).ok()?;
            (spawned > 0).then_some(ArcadeId::Pie { kind, spawned })
        },
        ["arcade", "hm", player, word, guessed, action @ ("a" | "b" | "q")] => {
            let guessed = u32::try_from(parse_hex(guessed, 7)?).ok()?;
            if guessed > ALL_LETTERS {
                return None;
            }
            let action = match *action {
                "a" => HangmanAction::GuessLow,
                "b" => HangmanAction::GuessHigh,
                _ => HangmanAction::Quit,
            };
            Some(ArcadeId::Hangman {
                game: HangmanGame {
                    player: parse_hex(player, 16)?,
                    word: u16::try_from(parse_hex(word, 4)?).ok()?,
                    guessed,
                },
                action,
            })
        },
        _ => None,
    }
}

impl FromStr for ArcadeId {
    type Err = ArcadeError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = input.split(':').collect();
        parse_parts(&parts)
            .ok_or_else(|| ArcadeError::InvalidCustomId(input.to_owned()))
    }
}
