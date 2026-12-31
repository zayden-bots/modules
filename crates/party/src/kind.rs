use std::fmt;
use std::str::FromStr;

use crate::error::PartyError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PromptKind {
    Truth,
    Dare,
    Nhie,
    Wyr,
    MostLikely,
    Spin,
    Trivia,
    Qotd,
    EightBall,
    Joke,
    Boredom,
    Fortune,
    ShipLine,
}

impl PromptKind {
    pub const ALL: [Self; 13] = [
        Self::Truth,
        Self::Dare,
        Self::Nhie,
        Self::Wyr,
        Self::MostLikely,
        Self::Spin,
        Self::Trivia,
        Self::Qotd,
        Self::EightBall,
        Self::Joke,
        Self::Boredom,
        Self::Fortune,
        Self::ShipLine,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Truth => "truth",
            Self::Dare => "dare",
            Self::Nhie => "nhie",
            Self::Wyr => "wyr",
            Self::MostLikely => "most_likely",
            Self::Spin => "spin",
            Self::Trivia => "trivia",
            Self::Qotd => "qotd",
            Self::EightBall => "eight_ball",
            Self::Joke => "joke",
            Self::Boredom => "boredom",
            Self::Fortune => "fortune",
            Self::ShipLine => "ship_line",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Truth => "Truth",
            Self::Dare => "Dare",
            Self::Nhie => "Never have I ever",
            Self::Wyr => "Would you rather",
            Self::MostLikely => "Most likely to",
            Self::Spin => "Spin the bottle",
            Self::Trivia => "Trivia",
            Self::Qotd => "Question of the day",
            Self::EightBall => "Magic 8-ball",
            Self::Joke => "Jokes",
            Self::Boredom => "Boredom ideas",
            Self::Fortune => "Fortunes",
            Self::ShipLine => "Ship lines",
        }
    }
}

impl FromStr for PromptKind {
    type Err = PartyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == s).ok_or_else(|| {
            PartyError::UnknownValue { field: "kind", value: s.to_owned() }
        })
    }
}

impl fmt::Display for PromptKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
