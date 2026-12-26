use std::fmt;
use std::str::FromStr;

use zayden_core::{Guard, StaffLevel};

use crate::error::PartyError;

pub const PREFIX: &str = "party:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TodPick {
    Truth,
    Dare,
}

impl TodPick {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Truth => "truth",
            Self::Dare => "dare",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "truth" => Some(Self::Truth),
            "dare" => Some(Self::Dare),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartyId {
    Tod(TodPick),
    TodRandom,
    TodSkip(TodPick),
    Nhie { round: u64, have: bool },
    NhieNext,
    Wyr { round: u64, option: usize },
    WyrNext,
    MostLikelyJoin { round: u64 },
    MostLikelyStart { round: u64 },
    MostLikelyVote { round: u64 },
    TriviaAnswer { round: i64, choice: usize },
    TriviaOpen { round: i64 },
    TriviaReveal { round: i64 },
    TriviaNext { round: i64 },
    TriviaMark { round: i64, user: i64, correct: bool },
    TriviaAnswerModal { round: i64 },
    TriviaAddModal,
    SpinAgain,
    PressF { round: u64 },
    EmoteReport,
}

impl PartyId {
    #[must_use]
    pub const fn guard(self) -> Guard {
        match self {
            Self::TriviaMark { .. } | Self::TriviaAddModal => {
                Guard::Staff(StaffLevel::Manager)
            },
            Self::MostLikelyStart { .. }
            | Self::TriviaReveal { .. }
            | Self::TriviaNext { .. } => Guard::InHandler,
            Self::Tod(_)
            | Self::TodRandom
            | Self::TodSkip(_)
            | Self::Nhie { .. }
            | Self::NhieNext
            | Self::Wyr { .. }
            | Self::WyrNext
            | Self::MostLikelyJoin { .. }
            | Self::MostLikelyVote { .. }
            | Self::TriviaAnswer { .. }
            | Self::TriviaOpen { .. }
            | Self::TriviaAnswerModal { .. }
            | Self::SpinAgain
            | Self::PressF { .. }
            | Self::EmoteReport => Guard::Anyone,
        }
    }
}

impl fmt::Display for PartyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Tod(pick) => write!(f, "party:tod:{}", pick.as_str()),
            Self::TodRandom => f.write_str("party:tod:random"),
            Self::TodSkip(pick) => write!(f, "party:tod:skip:{}", pick.as_str()),
            Self::Nhie { round, have } => {
                let side = if have { "have" } else { "never" };
                write!(f, "party:nhie:{round:016x}:{side}")
            },
            Self::NhieNext => f.write_str("party:nhie:next"),
            Self::Wyr { round, option } => {
                let side = if option == 0 { "a" } else { "b" };
                write!(f, "party:wyr:{round:016x}:{side}")
            },
            Self::WyrNext => f.write_str("party:wyr:next"),
            Self::MostLikelyJoin { round } => {
                write!(f, "party:ml:{round:016x}:join")
            },
            Self::MostLikelyStart { round } => {
                write!(f, "party:ml:{round:016x}:start")
            },
            Self::MostLikelyVote { round } => {
                write!(f, "party:ml:{round:016x}:vote")
            },
            Self::TriviaAnswer { round, choice } => {
                write!(f, "party:trivia:{:016x}:{choice}", round.cast_unsigned())
            },
            Self::TriviaOpen { round } => {
                write!(f, "party:trivia:{:016x}:open", round.cast_unsigned())
            },
            Self::TriviaReveal { round } => {
                write!(f, "party:trivia:{:016x}:reveal", round.cast_unsigned())
            },
            Self::TriviaNext { round } => {
                write!(f, "party:trivia:{:016x}:next", round.cast_unsigned())
            },
            Self::TriviaMark { round, user, correct } => {
                let flag = if correct { "c" } else { "i" };
                write!(
                    f,
                    "party:trivia:{:016x}:mark:{:016x}:{flag}",
                    round.cast_unsigned(),
                    user.cast_unsigned()
                )
            },
            Self::TriviaAnswerModal { round } => {
                write!(f, "party:trivia:{:016x}:answer", round.cast_unsigned())
            },
            Self::TriviaAddModal => f.write_str("party:triviaadd"),
            Self::SpinAgain => f.write_str("party:spin:again"),
            Self::PressF { round } => write!(f, "party:f:{round:016x}"),
            Self::EmoteReport => f.write_str("party:emote:report"),
        }
    }
}

fn parse_round(s: &str) -> Option<u64> {
    let valid =
        s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if valid { u64::from_str_radix(s, 16).ok() } else { None }
}

fn parse_parts(parts: &[&str]) -> Option<PartyId> {
    match parts {
        ["party", "tod", "random"] => Some(PartyId::TodRandom),
        ["party", "tod", "skip", pick] => TodPick::parse(pick).map(PartyId::TodSkip),
        ["party", "tod", pick] => TodPick::parse(pick).map(PartyId::Tod),
        ["party", "nhie", "next"] => Some(PartyId::NhieNext),
        ["party", "nhie", round, side @ ("have" | "never")] => {
            Some(PartyId::Nhie { round: parse_round(round)?, have: *side == "have" })
        },
        ["party", "wyr", "next"] => Some(PartyId::WyrNext),
        ["party", "wyr", round, side @ ("a" | "b")] => Some(PartyId::Wyr {
            round: parse_round(round)?,
            option: usize::from(*side == "b"),
        }),
        ["party", "ml", round, "join"] => {
            Some(PartyId::MostLikelyJoin { round: parse_round(round)? })
        },
        ["party", "ml", round, "start"] => {
            Some(PartyId::MostLikelyStart { round: parse_round(round)? })
        },
        ["party", "ml", round, "vote"] => {
            Some(PartyId::MostLikelyVote { round: parse_round(round)? })
        },
        ["party", "trivia", round, "open"] => {
            Some(PartyId::TriviaOpen { round: parse_round(round)?.cast_signed() })
        },
        ["party", "trivia", round, "reveal"] => {
            Some(PartyId::TriviaReveal { round: parse_round(round)?.cast_signed() })
        },
        ["party", "trivia", round, "next"] => {
            Some(PartyId::TriviaNext { round: parse_round(round)?.cast_signed() })
        },
        ["party", "trivia", round, "answer"] => Some(PartyId::TriviaAnswerModal {
            round: parse_round(round)?.cast_signed(),
        }),
        ["party", "trivia", round, "mark", user, flag @ ("c" | "i")] => {
            Some(PartyId::TriviaMark {
                round: parse_round(round)?.cast_signed(),
                user: parse_round(user)?.cast_signed(),
                correct: *flag == "c",
            })
        },
        ["party", "trivia", round, choice @ ("0" | "1" | "2" | "3")] => {
            Some(PartyId::TriviaAnswer {
                round: parse_round(round)?.cast_signed(),
                choice: choice.parse().ok()?,
            })
        },
        ["party", "triviaadd"] => Some(PartyId::TriviaAddModal),
        ["party", "spin", "again"] => Some(PartyId::SpinAgain),
        ["party", "f", round] => {
            Some(PartyId::PressF { round: parse_round(round)? })
        },
        ["party", "emote", "report"] => Some(PartyId::EmoteReport),
        _ => None,
    }
}

impl FromStr for PartyId {
    type Err = PartyError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = input.split(':').collect();
        parse_parts(&parts)
            .ok_or_else(|| PartyError::InvalidCustomId(input.to_owned()))
    }
}
