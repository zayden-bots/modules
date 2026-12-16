use jiff::{SignedDuration, Timestamp};
use moka::future::Cache;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use zayden_app::tasks::{NewTask, ScheduledTasks};
use zayden_core::{after_now, as_i64};

use crate::error::Result;
use crate::state::CountingState;

pub const FAIL_ROLE_EXPIRE: &str = "counting_fail_role_expire";
pub const SYNC: &str = "counting_sync";
pub const TOPIC: &str = "counting_topic";
pub const KINDS: &[&str] = &[FAIL_ROLE_EXPIRE, SYNC, TOPIC];

pub const SYNC_PREFIX: &str = "counting:sync";
pub const TOPIC_PREFIX: &str = "counting:topic";
pub const SYNC_DELAY_SECS: i64 = 120;
pub const TOPIC_DELAY_SECS: i64 = 600;
pub const MAX_RETRY_ATTEMPT: u8 = 3;
const RETRY_BASE_SECS: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailRolePayload {
    pub guild_id: u64,
    pub user_id: u64,
    pub role_id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelPayload {
    pub guild_id: u64,
    pub channel_id: u64,
    #[serde(default)]
    pub attempt: u8,
}

#[must_use]
pub fn fail_role_key(guild_id: u64, user_id: u64, role_id: u64) -> String {
    format!("counting:failrole:{guild_id:016x}:{user_id:016x}:{role_id:016x}")
}

#[must_use]
pub fn bucket_key(
    prefix: &str,
    channel: i64,
    now_secs: i64,
    delay_secs: i64,
) -> String {
    let bucket = now_secs.checked_div(delay_secs).unwrap_or(now_secs);
    format!("{prefix}:{channel:016x}:{bucket:x}")
}

#[must_use]
pub fn retry_key(base: &str, attempt: u8) -> String {
    format!("{base}:r{attempt}")
}

#[must_use]
pub fn continuation_key(base: &str, n: u32) -> String {
    format!("{base}:c{n}")
}

#[must_use]
pub fn base_key(key: &str) -> &str {
    key.splitn(5, ':')
        .map(str::len)
        .take(4)
        .reduce(|end, len| end + len + 1)
        .and_then(|end| key.get(..end))
        .unwrap_or(key)
}

#[must_use]
pub fn continuation_number(key: &str) -> u32 {
    key.split(':')
        .skip(4)
        .find_map(|part| part.strip_prefix('c')?.parse().ok())
        .unwrap_or(0)
}

#[must_use]
pub fn retry_delay(attempt: u8) -> SignedDuration {
    let factor = 1_i64.checked_shl(u32::from(attempt)).unwrap_or(i64::MAX);
    SignedDuration::from_secs(RETRY_BASE_SECS.saturating_mul(factor))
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

pub async fn enqueue(
    pool: &PgPool,
    application_id: i64,
    kind: &'static str,
    key: String,
    payload: ChannelPayload,
    run_at: Timestamp,
) -> Result<()> {
    let task =
        NewTask { kind, key, run_at, payload: serde_json::to_value(payload)? };
    ScheduledTasks::ensure(pool, application_id, &[task]).await?;
    Ok(())
}

pub async fn retry(
    pool: &PgPool,
    application_id: i64,
    kind: &'static str,
    base_key: &str,
    payload: ChannelPayload,
) -> Result<bool> {
    if payload.attempt >= MAX_RETRY_ATTEMPT {
        return Ok(false);
    }
    let attempt = payload.attempt.saturating_add(1);
    enqueue(
        pool,
        application_id,
        kind,
        retry_key(base_key, attempt),
        ChannelPayload { attempt, ..payload },
        after_now(retry_delay(payload.attempt)),
    )
    .await?;
    Ok(true)
}

struct Debounce {
    kind: &'static str,
    prefix: &'static str,
    delay_secs: i64,
}

const SYNC_DEBOUNCE: Debounce =
    Debounce { kind: SYNC, prefix: SYNC_PREFIX, delay_secs: SYNC_DELAY_SECS };
const TOPIC_DEBOUNCE: Debounce =
    Debounce { kind: TOPIC, prefix: TOPIC_PREFIX, delay_secs: TOPIC_DELAY_SECS };

async fn ensure_debounced(
    pending: &Cache<i64, ()>,
    pool: &PgPool,
    application_id: i64,
    debounce: &Debounce,
    guild_id: u64,
    channel_id: u64,
) -> Result<()> {
    let channel = as_i64(channel_id);
    if pending.contains_key(&channel) {
        return Ok(());
    }
    pending.insert(channel, ()).await;
    let key = bucket_key(
        debounce.prefix,
        channel,
        Timestamp::now().as_second(),
        debounce.delay_secs,
    );
    let payload = ChannelPayload { guild_id, channel_id, attempt: 0 };
    let run_at = after_now(SignedDuration::from_secs(debounce.delay_secs));
    let queued =
        enqueue(pool, application_id, debounce.kind, key, payload, run_at).await;
    if queued.is_err() {
        pending.invalidate(&channel).await;
    }
    queued
}

pub async fn ensure_sync(
    state: &CountingState,
    pool: &PgPool,
    application_id: i64,
    guild_id: u64,
    channel_id: u64,
) -> Result<()> {
    ensure_debounced(
        &state.sync_pending,
        pool,
        application_id,
        &SYNC_DEBOUNCE,
        guild_id,
        channel_id,
    )
    .await
}

pub async fn ensure_topic(
    state: &CountingState,
    pool: &PgPool,
    application_id: i64,
    guild_id: u64,
    channel_id: u64,
) -> Result<()> {
    ensure_debounced(
        &state.topic_pending,
        pool,
        application_id,
        &TOPIC_DEBOUNCE,
        guild_id,
        channel_id,
    )
    .await
}

pub async fn ensure_topic_now(
    pool: &PgPool,
    application_id: i64,
    guild_id: u64,
    channel_id: u64,
) -> Result<()> {
    let now = Timestamp::now();
    let key = format!(
        "{}:now",
        bucket_key(
            TOPIC_PREFIX,
            as_i64(channel_id),
            now.as_second(),
            TOPIC_DELAY_SECS
        )
    );
    let payload = ChannelPayload { guild_id, channel_id, attempt: 0 };
    enqueue(pool, application_id, TOPIC, key, payload, now).await
}

pub async fn ensure_sync_now(
    pool: &PgPool,
    application_id: i64,
    guild_id: u64,
    channel_id: u64,
) -> Result<()> {
    let now = Timestamp::now();
    let key = format!(
        "{}:now",
        bucket_key(
            SYNC_PREFIX,
            as_i64(channel_id),
            now.as_second(),
            SYNC_DELAY_SECS
        )
    );
    let payload = ChannelPayload { guild_id, channel_id, attempt: 0 };
    enqueue(pool, application_id, SYNC, key, payload, now).await
}
