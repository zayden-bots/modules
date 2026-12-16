use std::fmt;
use std::str::FromStr;

use crate::error::CountingError;
use crate::leaderboard::{Board, MAX_PAGE, Period};

pub const PREFIX: &str = "counting:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LbNav {
    Prev,
    Next,
}

impl LbNav {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Prev => "p",
            Self::Next => "n",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountingId {
    Leaderboard {
        board: Board,
        period: Period,
        channel_id: u64,
        page: u32,
        nav: LbNav,
    },
    GlobalLeaderboard {
        board: Board,
        period: Period,
        page: u32,
        nav: LbNav,
    },
}

impl fmt::Display for CountingId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Leaderboard { board, period, channel_id, page, nav } => write!(
                f,
                "counting:lb:{}:{}:{channel_id:016x}:{page}:{}",
                board.code(),
                period.code(),
                nav.as_str()
            ),
            Self::GlobalLeaderboard { board, period, page, nav } => write!(
                f,
                "counting:glb:{}:{}:{page}:{}",
                board.code(),
                period.code(),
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

fn single_char(s: &str) -> Option<char> {
    let mut chars = s.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

fn parse_parts(parts: &[&str]) -> Option<CountingId> {
    match parts {
        ["counting", "lb", board, period, channel, page, nav @ ("p" | "n")] => {
            let nav = if *nav == "p" { LbNav::Prev } else { LbNav::Next };
            Some(CountingId::Leaderboard {
                board: Board::from_code(single_char(board)?)?,
                period: Period::from_code(single_char(period)?)?,
                channel_id: parse_hex(channel, 16)?,
                page: parse_page(page)?,
                nav,
            })
        },
        ["counting", "glb", board, period, page, nav @ ("p" | "n")] => {
            let nav = if *nav == "p" { LbNav::Prev } else { LbNav::Next };
            Some(CountingId::GlobalLeaderboard {
                board: Board::from_code(single_char(board)?)?,
                period: Period::from_code(single_char(period)?)?,
                page: parse_page(page)?,
                nav,
            })
        },
        _ => None,
    }
}

impl FromStr for CountingId {
    type Err = CountingError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = input.split(':').collect();
        parse_parts(&parts)
            .ok_or_else(|| CountingError::InvalidCustomId(input.to_owned()))
    }
}
