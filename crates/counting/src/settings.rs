use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use serenity::all::Permissions;
use serenity::secrets::SecretString;
use sqlx::PgPool;

use crate::error::{CountingError, Result};
use crate::sequence::Sequence;
use crate::system::NumberSystem;

pub const FREE_CHANNELS: i64 = 1;
pub const PRO_CHANNELS: i64 = 5;
pub const MAX_BYPASS_ROLES: usize = 25;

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
    pub system: NumberSystem,
    pub sequence: Sequence,
    pub delete_wrong: bool,
    pub cooldown_secs: i32,
    pub checkpoint_every: i64,
    pub bypass_role_ids: Vec<i64>,
    pub webhook: bool,
    pub render_math: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RulesPatch {
    pub consecutive: Option<i64>,
    pub talking: Option<bool>,
    pub ignore_bots: Option<bool>,
    pub math: Option<bool>,
    pub delete_wrong: Option<bool>,
    pub cooldown_secs: Option<i64>,
    pub checkpoint_every: Option<i64>,
    pub render_math: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct WebhookCreds {
    pub id: i64,
    pub token: SecretString,
}

fn creds(id: Option<i64>, token: Option<String>) -> Option<WebhookCreds> {
    Some(WebhookCreds {
        id: id?,
        token: SecretString::new(Arc::from(token?.as_str())),
    })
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
    system: String,
    sequence: String,
    start: i64,
    step: i64,
    delete_wrong: bool,
    cooldown_secs: i32,
    fail_action: String,
    checkpoint_every: i64,
    bypass_role_ids: Vec<i64>,
    webhook: bool,
    render_math: bool,
}

impl From<ConfigRow> for ChannelConfig {
    fn from(row: ConfigRow) -> Self {
        Self {
            system: NumberSystem::from_db(&row.system).unwrap_or_default(),
            sequence: Sequence::from_db(&row.sequence, row.start, row.step)
                .unwrap_or(Sequence::Step { start: row.start, step: row.step }),
            delete_wrong: row.delete_wrong,
            cooldown_secs: row.cooldown_secs,
            checkpoint_every: if row.fail_action == "checkpoint" {
                row.checkpoint_every
            } else {
                0
            },
            bypass_role_ids: row.bypass_role_ids,
            webhook: row.webhook,
            render_math: row.render_math,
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
        "SELECT channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math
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
        "SELECT channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math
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
        "UPDATE counting_channels SET enabled = FALSE, webhook = FALSE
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
    let cooldown = patch
        .cooldown_secs
        .map(|value| {
            i32::try_from(value)
                .ok()
                .filter(|value| (0..=86_400).contains(value))
                .ok_or(CountingError::InvalidCooldown)
        })
        .transpose()?;
    let checkpoint = patch
        .checkpoint_every
        .map(|value| {
            Some(value)
                .filter(|value| (0..=1_000_000).contains(value))
                .ok_or(CountingError::InvalidCheckpoint)
        })
        .transpose()?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET
            consecutive = COALESCE($3, consecutive),
            talking = COALESCE($4, talking),
            ignore_bots = COALESCE($5, ignore_bots),
            math = COALESCE($6, math),
            delete_wrong = COALESCE($7, delete_wrong),
            cooldown_secs = COALESCE($8, cooldown_secs),
            checkpoint_every = COALESCE($9, checkpoint_every),
            render_math = COALESCE($10, render_math),
            fail_action = CASE WHEN $9::bigint IS NULL THEN fail_action
                WHEN $9 > 0 THEN 'checkpoint' ELSE 'reset' END
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math",
        guild_id,
        channel_id,
        consecutive,
        patch.talking,
        patch.ignore_bots,
        patch.math,
        patch.delete_wrong,
        cooldown,
        checkpoint,
        patch.render_math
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
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math",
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

pub async fn add_bypass_role(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    role_id: i64,
) -> Result<ChannelConfig> {
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET bypass_role_ids = array_append(bypass_role_ids, $3)
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
            AND NOT ($3 = ANY(bypass_role_ids)) AND cardinality(bypass_role_ids) < 25
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math",
        guild_id,
        channel_id,
        role_id
    )
    .fetch_optional(pool)
    .await?;
    if let Some(row) = row {
        return Ok(row.into());
    }
    let config = load(pool, channel_id)
        .await?
        .filter(|config| config.guild_id == guild_id)
        .ok_or(CountingError::NotCountingChannel)?;
    if config.bypass_role_ids.contains(&role_id) {
        Ok(config)
    } else {
        Err(CountingError::BypassRoleLimit)
    }
}

pub async fn remove_bypass_role(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    role_id: i64,
) -> Result<ChannelConfig> {
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET bypass_role_ids = array_remove(bypass_role_ids, $3)
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math",
        guild_id,
        channel_id,
        role_id
    )
    .fetch_optional(pool)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    Ok(row.into())
}

pub async fn webhook_creds(
    pool: &PgPool,
    channel_id: i64,
) -> Result<Option<WebhookCreds>> {
    let row = sqlx::query!(
        "SELECT w.webhook_id, w.token FROM counting_webhooks w
        JOIN counting_channels c ON c.channel_id = w.channel_id
        WHERE w.channel_id = $1 AND c.enabled AND c.webhook",
        channel_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|row| creds(Some(row.webhook_id), Some(row.token))))
}

pub async fn stored_webhook(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<Option<WebhookCreds>> {
    let row = sqlx::query!(
        r#"SELECT w.webhook_id AS "webhook_id?", w.token AS "token?"
        FROM counting_channels c
        LEFT JOIN counting_webhooks w ON w.channel_id = c.channel_id
        WHERE c.guild_id = $1 AND c.channel_id = $2 AND c.enabled"#,
        guild_id,
        channel_id
    )
    .fetch_optional(pool)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    Ok(creds(row.webhook_id, row.token))
}

pub async fn enable_webhook(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    new_creds: Option<(i64, &str)>,
) -> Result<(ChannelConfig, bool)> {
    let mut tx = pool.begin().await?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET webhook = TRUE
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math",
        guild_id,
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    let inserted = if let Some((id, token)) = new_creds {
        sqlx::query!(
            "INSERT INTO counting_webhooks (channel_id, webhook_id, token)
            VALUES ($1, $2, $3) ON CONFLICT (channel_id) DO NOTHING",
            channel_id,
            id,
            token
        )
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1
    } else {
        false
    };
    tx.commit().await?;
    Ok((row.into(), inserted))
}

pub async fn disable_webhook(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<(ChannelConfig, Option<WebhookCreds>)> {
    let mut tx = pool.begin().await?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET webhook = FALSE
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math",
        guild_id,
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    let old = sqlx::query!(
        "DELETE FROM counting_webhooks WHERE channel_id = $1 RETURNING webhook_id, token",
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((
        row.into(),
        old.and_then(|old| creds(Some(old.webhook_id), Some(old.token))),
    ))
}

pub async fn take_webhook(
    pool: &PgPool,
    channel_id: i64,
) -> Result<Option<WebhookCreds>> {
    let old = sqlx::query!(
        "DELETE FROM counting_webhooks WHERE channel_id = $1 RETURNING webhook_id, token",
        channel_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(old.and_then(|old| creds(Some(old.webhook_id), Some(old.token))))
}

pub async fn drop_broken_webhook(
    pool: &PgPool,
    channel_id: i64,
    webhook_id: i64,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let deleted = sqlx::query!(
        "DELETE FROM counting_webhooks WHERE channel_id = $1 AND webhook_id = $2",
        channel_id,
        webhook_id
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if deleted > 0 {
        sqlx::query!(
            "UPDATE counting_channels SET webhook = FALSE WHERE channel_id = $1",
            channel_id
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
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
