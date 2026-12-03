use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use zayden_app::tasks::{NewTask, ScheduledTasks};

use crate::error::Result;

pub const MOST_LIKELY_CLOSE: &str = "party_most_likely_close";
pub const TRIVIA_CLOSE: &str = "party_trivia_close";
pub const KINDS: &[&str] = &[MOST_LIKELY_CLOSE, TRIVIA_CLOSE];

pub const MOST_LIKELY_JOIN: SignedDuration = SignedDuration::from_mins(3);
pub const MOST_LIKELY_VOTE: SignedDuration = SignedDuration::from_mins(2);
pub const TRIVIA_ANSWER: SignedDuration = SignedDuration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundMessage {
    pub round: u64,
    pub channel_id: u64,
    pub message_id: u64,
}

#[must_use]
pub fn key(kind: &'static str, round: u64) -> String {
    let prefix = match kind {
        MOST_LIKELY_CLOSE => "ml",
        TRIVIA_CLOSE => "trivia",
        other => other,
    };
    format!("party:{prefix}:{round:016x}")
}

pub async fn schedule(
    pool: &PgPool,
    application_id: i64,
    kind: &'static str,
    at: RoundMessage,
    run_at: Timestamp,
) -> Result<()> {
    let key = key(kind, at.round);
    let task = NewTask {
        kind,
        key: key.clone(),
        run_at,
        payload: serde_json::to_value(at)?,
    };
    ScheduledTasks::replace(pool, application_id, &key, &[task]).await?;
    Ok(())
}

pub async fn cancel(
    pool: &PgPool,
    application_id: i64,
    kind: &'static str,
    round: u64,
) -> Result<()> {
    ScheduledTasks::cancel(pool, application_id, &key(kind, round)).await?;
    Ok(())
}
