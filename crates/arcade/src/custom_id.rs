use std::fmt;
use std::str::FromStr;

use crate::error::ArcadeError;
use crate::game::Game;
use crate::hangman::ALL_LETTERS;
use crate::pie::PieKind;
use crate::scores::MAX_PAGE;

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
pub enum LbNav {
    Prev,
    Next,
    Me,
}

impl LbNav {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Prev => "p",
            Self::Next => "n",
            Self::Me => "m",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcadeId {
    Pie { kind: PieKind, spawned: i64 },
    Hangman { game: HangmanGame, action: HangmanAction },
    Leaderboard { game: Game, global: bool, page: u32, nav: LbNav },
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
            Self::Leaderboard { game, global, page, nav } => write!(
                f,
                "arcade:lb:{}:{}:{page}:{}",
                game.as_str(),
                if global { "w" } else { "g" },
                nav.as_str()
            ),
        }
    }
}

fn parse_hex(s: &str, width: usize) -> Option<u64> {
    let valid = s.len() == width
        && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if valid { u64::from_str_radix(s, 16).ok() } else { None }
}

fn parse_page(s: &str) -> Option<u32> {
    let valid = !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit());
    let page: u32 = if valid { s.parse().ok()? } else { return None };
    (1..=MAX_PAGE).contains(&page).then_some(page)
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
        [
            "arcade",
            "lb",
            game,
            scope @ ("g" | "w"),
            page,
            nav @ ("p" | "n" | "m"),
        ] => {
            let nav = match *nav {
                "p" => LbNav::Prev,
                "n" => LbNav::Next,
                _ => LbNav::Me,
            };
            Some(ArcadeId::Leaderboard {
                game: Game::parse(game)?,
                global: *scope == "w",
                page: parse_page(page)?,
                nav,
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
