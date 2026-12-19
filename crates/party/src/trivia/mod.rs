pub mod config;
pub(crate) mod cron;
pub mod grade;
pub mod judge;
pub mod leaderboard;
pub mod question;
pub mod roles;
pub mod store;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use zayden_app::applications::Slot;

use crate::error::{PartyError, Result};
use crate::prompt::Trivia;

pub const REVEAL_CHOICES: [(&str, i32); 9] = [
    ("30 seconds", 30),
    ("1 minute", 60),
    ("5 minutes", 300),
    ("15 minutes", 900),
    ("1 hour", 3600),
    ("6 hours", 21600),
    ("1 day", 86400),
    ("3 days", 259_200),
    ("1 week", 604_800),
];

pub(crate) fn validate_reveal_secs(secs: i32) -> Result<()> {
    if (10..=604_800).contains(&secs) {
        Ok(())
    } else {
        Err(PartyError::InvalidRevealSecs)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub prompt_id: Option<i64>,
    pub body: String,
    pub format: Trivia,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Round {
    pub id: i64,
    pub session_id: i64,
    pub guild_id: i64,
    pub application_id: i64,
    pub slot: Slot,
    pub channel_id: i64,
    pub host_id: i64,
    pub reveal_secs: i32,
    pub round_no: i32,
    pub question: Question,
    pub message_id: Option<i64>,
    pub deadline: Timestamp,
    pub revealed_at: Option<Timestamp>,
}

impl Round {
    #[must_use]
    pub fn is_open(&self, now: Timestamp) -> bool {
        self.revealed_at.is_none() && now < self.deadline
    }

    #[must_use]
    pub fn key(&self) -> QuestionKey {
        let Some(prompt_id) = self.question.prompt_id else {
            return QuestionKey::Round(self.id);
        };
        let mut hasher = DefaultHasher::new();
        self.question.body.hash(&mut hasher);
        match &self.question.format {
            Trivia::Choice { choices, .. } => choices.hash(&mut hasher),
            Trivia::Open { accepted } => accepted.hash(&mut hasher),
        }
        QuestionKey::Prompt {
            guild_id: self.guild_id,
            prompt_id,
            revision: hasher.finish(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuestionKey {
    Prompt { guild_id: i64, prompt_id: i64, revision: u64 },
    Round(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Choice(usize),
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pending,
    Correct,
    Incorrect,
}

impl Verdict {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Correct => "correct",
            Self::Incorrect => "incorrect",
        }
    }
}

impl FromStr for Verdict {
    type Err = PartyError;

    fn from_str(s: &str) -> Result<Self> {
        [Self::Pending, Self::Correct, Self::Incorrect]
            .into_iter()
            .find(|verdict| verdict.as_str() == s)
            .ok_or_else(|| PartyError::UnknownValue {
                field: "verdict",
                value: s.to_owned(),
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grader {
    Auto,
    Model,
    Staff,
}

impl Grader {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Model => "model",
            Self::Staff => "staff",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub user_id: i64,
    pub response: Response,
    pub verdict: Verdict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    All,
    Week,
    Month,
}

fn day_start(date: Date) -> Option<Timestamp> {
    TimeZone::UTC.to_timestamp(date.at(0, 0, 0, 0)).ok()
}

pub(crate) fn utc_date(timestamp: Timestamp) -> Date {
    TimeZone::UTC.to_datetime(timestamp).date()
}

impl Period {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All time",
            Self::Week => "This week",
            Self::Month => "This month",
        }
    }

    #[must_use]
    pub fn current_start(self, now: Timestamp) -> Option<Timestamp> {
        let today = utc_date(now);
        match self {
            Self::All => None,
            Self::Week => {
                let offset = i64::from(today.weekday().to_monday_zero_offset());
                let monday = today.checked_sub(Span::new().days(offset)).ok()?;
                day_start(monday)
            },
            Self::Month => day_start(today.first_of_month()),
        }
    }

    #[must_use]
    pub fn previous(self, now: Timestamp) -> Option<(Timestamp, Timestamp)> {
        let end = self.current_start(now)?;
        let end_date = utc_date(end);
        let start_date = match self {
            Self::All => return None,
            Self::Week => end_date.checked_sub(Span::new().days(7)).ok()?,
            Self::Month => end_date.checked_sub(Span::new().months(1)).ok()?,
        };
        Some((day_start(start_date)?, end))
    }
}

impl FromStr for Period {
    type Err = PartyError;

    fn from_str(s: &str) -> Result<Self> {
        [Self::All, Self::Week, Self::Month]
            .into_iter()
            .find(|period| period.as_str() == s)
            .ok_or_else(|| PartyError::UnknownValue {
                field: "period",
                value: s.to_owned(),
            })
    }
}

#[must_use]
pub fn reveal_label(secs: i32) -> String {
    for (unit, suffix) in [(604_800, 'w'), (86_400, 'd'), (3_600, 'h'), (60, 'm')] {
        if secs >= unit && secs % unit == 0 {
            return format!("{}{suffix}", secs / unit);
        }
    }
    format!("{secs}s")
}
