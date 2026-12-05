use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use zayden_app::tasks::{NewTask, ScheduledTasks};

use crate::error::Result;

pub const FAIL_ROLE_EXPIRE: &str = "counting_fail_role_expire";
pub const KINDS: &[&str] = &[FAIL_ROLE_EXPIRE];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailRolePayload {
    pub guild_id: u64,
    pub user_id: u64,
    pub role_id: u64,
}

#[must_use]
pub fn fail_role_key(guild_id: u64, user_id: u64, role_id: u64) -> String {
    format!("counting:failrole:{guild_id:016x}:{user_id:016x}:{role_id:016x}")
}

pub async fn schedule(
    pool: &PgPool,
    application_id: i64,
    payload: FailRolePayload,
    run_at: Timestamp,
) -> Result<()> {
    let key = fail_role_key(payload.guild_id, payload.user_id, payload.role_id);
    let task = NewTask {
        kind: FAIL_ROLE_EXPIRE,
        key: key.clone(),
        run_at,
        payload: serde_json::to_value(payload)?,
    };
    ScheduledTasks::replace(pool, application_id, &key, &[task]).await?;
    Ok(())
}
