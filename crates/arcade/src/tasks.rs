use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use zayden_app::tasks::{NewTask, ScheduledTasks};

use crate::error::Result;

pub const PIE_EXPIRE: &str = "arcade_pie_expire";
pub const SCRAMBLE_CLOSE: &str = "arcade_scramble_close";
pub const KINDS: &[&str] = &[PIE_EXPIRE, SCRAMBLE_CLOSE];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PieMessage {
    pub channel_id: u64,
    pub message_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScramblePayload {
    pub round: u64,
    pub channel_id: u64,
    pub message_id: u64,
    pub word: String,
}

#[must_use]
pub fn pie_key(message_id: u64) -> String {
    format!("arcade:pie:{message_id:016x}")
}

#[must_use]
pub fn scramble_key(round: u64) -> String {
    format!("arcade:scramble:{round:016x}")
}

pub async fn schedule(
    pool: &PgPool,
    application_id: i64,
    kind: &'static str,
    key: String,
    payload: serde_json::Value,
    run_at: Timestamp,
) -> Result<()> {
    let task = NewTask { kind, key: key.clone(), run_at, payload };
    ScheduledTasks::replace(pool, application_id, &key, &[task]).await?;
    Ok(())
}

pub async fn cancel(pool: &PgPool, application_id: i64, key: &str) -> Result<()> {
    ScheduledTasks::cancel(pool, application_id, key).await?;
    Ok(())
}
