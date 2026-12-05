use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use serenity::all::Permissions;
use sqlx::PgPool;

use crate::error::{CountingError, Result};

pub const FREE_CHANNELS: i64 = 1;
pub const PRO_CHANNELS: i64 = 5;

pub const UNSAFE_ROLE_PERMISSIONS: Permissions = Permissions::ADMINISTRATOR
    .union(Permissions::MANAGE_GUILD)
    .union(Permissions::MANAGE_ROLES)
    .union(Permissions::MANAGE_CHANNELS)
    .union(Permissions::MANAGE_MESSAGES)
    .union(Permissions::MANAGE_WEBHOOKS)
    .union(Permissions::MANAGE_NICKNAMES)
    .union(Permissions::MANAGE_THREADS)
    .union(Permissions::MANAGE_EVENTS)
    .union(Permissions::KICK_MEMBERS)
    .union(Permissions::BAN_MEMBERS)
    .union(Permissions::MODERATE_MEMBERS)
    .union(Permissions::MENTION_EVERYONE)
    .union(Permissions::VIEW_AUDIT_LOG)
    .union(Permissions::MOVE_MEMBERS)
    .union(Permissions::MUTE_MEMBERS)
    .union(Permissions::DEAFEN_MEMBERS);

#[must_use]
pub const fn is_safe_fail_role(
    guild_id: u64,
    role_id: u64,
    managed: bool,
    permissions: Permissions,
) -> bool {
    role_id != guild_id
        && !managed
        && !permissions.intersects(UNSAFE_ROLE_PERMISSIONS)
}

pub async fn disable_deleted(pool: &PgPool, channel_id: i64) -> Result<bool> {
    let changed = sqlx::query!(
        "UPDATE counting_channels SET enabled = FALSE WHERE channel_id = $1 AND enabled",
        channel_id
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(changed > 0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelConfig {
    pub channel_id: i64,
    pub guild_id: i64,
    pub consecutive: u8,
    pub talking: bool,
    pub ignore_bots: bool,
    pub math: bool,
    pub fail_role_id: Option<i64>,
    pub fail_role_secs: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RulesPatch {
    pub consecutive: Option<i64>,
    pub talking: Option<bool>,
    pub ignore_bots: Option<bool>,
    pub math: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    New,
    Reenabled,
    AlreadyOn,
}

struct ConfigRow {
    channel_id: i64,
    guild_id: i64,
    consecutive: i16,
    talking: bool,
    ignore_bots: bool,
    math: bool,
    fail_role_id: Option<i64>,
    fail_role_secs: i32,
}

impl From<ConfigRow> for ChannelConfig {
    fn from(row: ConfigRow) -> Self {
        Self {
            channel_id: row.channel_id,
            guild_id: row.guild_id,
            consecutive: u8::try_from(row.consecutive).unwrap_or(1),
            talking: row.talking,
            ignore_bots: row.ignore_bots,
            math: row.math,
            fail_role_id: row.fail_role_id,
            fail_role_secs: row.fail_role_secs,
        }
    }
}

pub async fn load(pool: &PgPool, channel_id: i64) -> Result<Option<ChannelConfig>> {
    let row = sqlx::query_as!(
        ConfigRow,
        "SELECT channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs
        FROM counting_channels WHERE channel_id = $1 AND enabled",
        channel_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(ChannelConfig::from))
}

pub async fn list(pool: &PgPool, guild_id: i64) -> Result<Vec<ChannelConfig>> {
    let rows = sqlx::query_as!(
        ConfigRow,
        "SELECT channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs
        FROM counting_channels WHERE guild_id = $1 AND enabled
        ORDER BY created_at, channel_id",
        guild_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(ChannelConfig::from).collect())
}

pub async fn add_channel(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    pro: bool,
) -> Result<Added> {
    let mut tx = pool.begin().await?;
    sqlx::query!(
        "INSERT INTO guilds (id) VALUES ($1) ON CONFLICT DO NOTHING",
        guild_id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("SELECT id FROM guilds WHERE id = $1 FOR NO KEY UPDATE", guild_id)
        .fetch_one(&mut *tx)
        .await?;

    let existing = sqlx::query!(
        "SELECT guild_id, enabled FROM counting_channels WHERE channel_id = $1",
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(row) = &existing {
        if row.guild_id != guild_id {
            return Err(CountingError::NotCountingChannel);
        }
        if row.enabled {
            tx.commit().await?;
            return Ok(Added::AlreadyOn);
        }
    }

    let count = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "count!" FROM counting_channels WHERE guild_id = $1 AND enabled"#,
        guild_id
    )
    .fetch_one(&mut *tx)
    .await?;
    let limit = if pro { PRO_CHANNELS } else { FREE_CHANNELS };
    if count >= limit {
        return Err(if pro {
            CountingError::ChannelLimit
        } else {
            CountingError::ChannelLimitFree
        });
    }

    sqlx::query!(
        "INSERT INTO counting_channels (channel_id, guild_id) VALUES ($2, $1)
        ON CONFLICT (channel_id) DO UPDATE SET enabled = TRUE
        WHERE counting_channels.guild_id = EXCLUDED.guild_id",
        guild_id,
        channel_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(if existing.is_some() { Added::Reenabled } else { Added::New })
}

pub async fn remove_channel(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<bool> {
    let changed = sqlx::query!(
        "UPDATE counting_channels SET enabled = FALSE
        WHERE guild_id = $1 AND channel_id = $2 AND enabled",
        guild_id,
        channel_id
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(changed > 0)
}

pub async fn update_rules(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    patch: RulesPatch,
) -> Result<ChannelConfig> {
    let consecutive = patch
        .consecutive
        .map(|value| {
            i16::try_from(value)
                .ok()
                .filter(|value| (0..=10).contains(value))
                .ok_or(CountingError::InvalidConsecutive)
        })
        .transpose()?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET
            consecutive = COALESCE($3, consecutive),
            talking = COALESCE($4, talking),
            ignore_bots = COALESCE($5, ignore_bots),
            math = COALESCE($6, math)
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs",
        guild_id,
        channel_id,
        consecutive,
        patch.talking,
        patch.ignore_bots,
        patch.math
    )
    .fetch_optional(pool)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    Ok(row.into())
}

pub async fn set_fail_role(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    role_id: Option<i64>,
    minutes: i64,
) -> Result<ChannelConfig> {
    let secs = i32::try_from(minutes)
        .ok()
        .filter(|minutes| (0..=43_200).contains(minutes))
        .and_then(|minutes| minutes.checked_mul(60))
        .ok_or(CountingError::InvalidDuration)?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET fail_role_id = $3, fail_role_secs = $4
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs",
        guild_id,
        channel_id,
        role_id,
        secs
    )
    .fetch_optional(pool)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    Ok(row.into())
}

pub struct ConfigCache {
    cache: Cache<i64, Option<Arc<ChannelConfig>>>,
}

impl ConfigCache {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: Cache::builder()
                .max_capacity(50_000)
                .time_to_live(Duration::from_secs(60))
                .build(),
        }
    }

    pub async fn get(
        &self,
        pool: &PgPool,
        channel_id: i64,
    ) -> Result<Option<Arc<ChannelConfig>>> {
        if let Some(cached) = self.cache.get(&channel_id).await {
            return Ok(cached);
        }

        let config = load(pool, channel_id).await?.map(Arc::new);
        self.cache.insert(channel_id, config.clone()).await;
        Ok(config)
    }

    pub async fn invalidate(&self, channel_id: i64) {
        self.cache.invalidate(&channel_id).await;
    }
}

impl Default for ConfigCache {
    fn default() -> Self {
        Self::new()
    }
}
