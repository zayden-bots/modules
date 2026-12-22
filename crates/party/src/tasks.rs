use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use zayden_app::tasks::{NewTask, ScheduledTasks};

use crate::error::Result;

pub const MOST_LIKELY_CLOSE: &str = "party_most_likely_close";
pub const TRIVIA_CLOSE: &str = "party_trivia_close";
pub const TRIVIA_SCORE: &str = "party_trivia_score";
pub const KINDS: &[&str] = &[MOST_LIKELY_CLOSE, TRIVIA_CLOSE, TRIVIA_SCORE];

pub const MOST_LIKELY_JOIN: SignedDuration = SignedDuration::from_mins(3);
pub const MOST_LIKELY_VOTE: SignedDuration = SignedDuration::from_mins(2);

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

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct TriviaClose {
    pub round_id: i64,
}

fn trivia_key(round_id: i64) -> String {
    format!("party:trivia:{:016x}", round_id.cast_unsigned())
}

pub async fn schedule_trivia(
    pool: &PgPool,
    application_id: i64,
    round_id: i64,
    run_at: Timestamp,
) -> Result<()> {
    let key = trivia_key(round_id);
    let task = NewTask {
        kind: TRIVIA_CLOSE,
        key: key.clone(),
        run_at,
        payload: serde_json::to_value(TriviaClose { round_id })?,
    };
    ScheduledTasks::replace(pool, application_id, &key, &[task]).await?;
    Ok(())
}

pub async fn cancel_trivia(
    pool: &PgPool,
    application_id: i64,
    round_id: i64,
) -> Result<()> {
    ScheduledTasks::cancel(pool, application_id, &trivia_key(round_id)).await?;
    Ok(())
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct TriviaScore {
    pub round_id: i64,
}

/// Queues one scoring task per round; a round already queued stays as it is.
pub async fn ensure_trivia_scores(
    pool: &PgPool,
    application_id: i64,
    rounds: &[i64],
) -> Result<()> {
    let run_at = Timestamp::now();
    let tasks = rounds
        .iter()
        .map(|&round_id| {
            Ok(NewTask {
                kind: TRIVIA_SCORE,
                key: format!("{TRIVIA_SCORE}:{round_id}"),
                run_at,
                payload: serde_json::to_value(TriviaScore { round_id })?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    ScheduledTasks::ensure(pool, application_id, &tasks).await?;
    Ok(())
}
