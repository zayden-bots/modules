pub mod config;
pub mod grade;
pub mod judge;
pub mod question;
pub mod score;
pub mod source;
pub mod store;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use jiff::Timestamp;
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
    /// The question's key at the session's source, when it came from outside party.
    pub source_key: Option<String>,
    pub body: String,
    pub format: Trivia,
}

impl Question {
    /// Whether the host wrote it for this round.
    #[must_use]
    pub const fn is_one_off(&self) -> bool {
        self.prompt_id.is_none() && self.source_key.is_none()
    }

    fn revision(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.body.hash(&mut hasher);
        match &self.format {
            Trivia::Choice { choices, .. } => choices.hash(&mut hasher),
            Trivia::Open { accepted } => accepted.hash(&mut hasher),
        }
        hasher.finish()
    }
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
    pub source: String,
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
        let guild_id = self.guild_id;
        let question = &self.question;
        match (&question.source_key, question.prompt_id) {
            (Some(key), _) => QuestionKey::Source {
                guild_id,
                source: self.source.clone(),
                key: key.clone(),
                revision: question.revision(),
            },
            (None, Some(prompt_id)) => QuestionKey::Prompt {
                guild_id,
                prompt_id,
                revision: question.revision(),
            },
            (None, None) => QuestionKey::Round(self.id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum QuestionKey {
    Prompt { guild_id: i64, prompt_id: i64, revision: u64 },
    Source { guild_id: i64, source: String, key: String, revision: u64 },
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

#[must_use]
pub fn reveal_label(secs: i32) -> String {
    for (unit, suffix) in [(604_800, 'w'), (86_400, 'd'), (3_600, 'h'), (60, 'm')] {
        if secs >= unit && secs % unit == 0 {
            return format!("{}{suffix}", secs / unit);
        }
    }
    format!("{secs}s")
}
