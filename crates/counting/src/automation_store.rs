use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use sqlx::PgPool;

use crate::automation::{
    self,
    Action,
    FREE_RULES,
    NOTIFY_CHANNEL_CAP,
    NOTIFY_EACH_MIN,
    NOTIFY_USER_CAP,
    Notification,
    NotifyMode,
    Rule,
    Trigger,
};
use crate::error::{CountingError, Result};
use crate::holders;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Automation {
    pub rules: Vec<Rule>,
    pub notifications: Vec<Notification>,
    pub liveboard: bool,
    pub position_roles: bool,
}

struct RuleRow {
    id: i64,
    trigger_kind: String,
    n: i64,
    action_kind: String,
    role_id: Option<i64>,
    content: Option<String>,
    pattern: Option<String>,
    target: Option<i64>,
}

impl RuleRow {
    fn into_rule(self) -> Option<Rule> {
        Some(Rule {
            id: self.id,
            trigger: Trigger::from_db(
                &self.trigger_kind,
                self.n,
                self.pattern.as_deref(),
            )?,
            action: Action::from_db(
                &self.action_kind,
                self.role_id,
                self.content,
                self.target,
            )?,
        })
    }
}

struct NotificationRow {
    id: i64,
    user_id: i64,
    mode: String,
    n: i64,
}

impl NotificationRow {
    fn into_notification(self) -> Option<Notification> {
        Some(Notification {
            id: self.id,
            user_id: self.user_id,
            mode: NotifyMode::from_db(&self.mode)?,
            n: self.n,
        })
    }
}

async fn load(pool: &PgPool, channel_id: i64) -> Result<Automation> {
    let rules = sqlx::query_as!(
        RuleRow,
        "SELECT id, trigger_kind, n, action_kind, role_id, content, pattern, target
        FROM counting_rules WHERE channel_id = $1 ORDER BY id",
        channel_id
    )
    .fetch_all(pool)
    .await?;
    let notifications = sqlx::query_as!(
        NotificationRow,
        "SELECT id, user_id, mode, n FROM counting_notifications
        WHERE channel_id = $1 ORDER BY id",
        channel_id
    )
    .fetch_all(pool)
    .await?;
    let liveboard = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM counting_liveboards WHERE channel_id = $1) AS "exists!""#,
        channel_id
    )
    .fetch_one(pool)
    .await?;
    let position_roles = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM counting_position_roles WHERE channel_id = $1) AS "exists!""#,
        channel_id
    )
    .fetch_one(pool)
    .await?;
    Ok(Automation {
        rules: rules.into_iter().filter_map(RuleRow::into_rule).collect(),
        notifications: notifications
            .into_iter()
            .filter_map(NotificationRow::into_notification)
            .collect(),
        liveboard,
        position_roles,
    })
}

pub struct AutomationCache {
    cache: Cache<i64, Arc<Automation>>,
}

impl AutomationCache {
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
    ) -> Result<Arc<Automation>> {
        if let Some(cached) = self.cache.get(&channel_id).await {
            return Ok(cached);
        }
        let automation = Arc::new(load(pool, channel_id).await?);
        self.cache.insert(channel_id, Arc::clone(&automation)).await;
        Ok(automation)
    }

    pub async fn invalidate(&self, channel_id: i64) {
        self.cache.invalidate(&channel_id).await;
    }
}

impl Default for AutomationCache {
    fn default() -> Self {
        Self::new()
    }
}

pub async fn add_rule(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    trigger: &Trigger,
    action: &Action,
    limit: usize,
) -> Result<i64> {
    automation::validate(trigger, action)?;
    let mut tx = pool.begin().await?;
    sqlx::query_scalar!(
        "SELECT channel_id FROM counting_channels
        WHERE channel_id = $1 AND guild_id = $2 AND enabled FOR UPDATE",
        channel_id,
        guild_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    let count = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "count!" FROM counting_rules WHERE channel_id = $1"#,
        channel_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if usize::try_from(count).unwrap_or(usize::MAX) >= limit {
        return Err(if limit == FREE_RULES {
            CountingError::RuleLimitFree
        } else {
            CountingError::RuleLimit
        });
    }
    let id = sqlx::query_scalar!(
        "INSERT INTO counting_rules (channel_id, trigger_kind, n, action_kind, role_id, content, pattern, target)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
        channel_id,
        trigger.kind(),
        trigger.n(),
        action.kind(),
        action.role_id(),
        action.content(),
        trigger.pattern(),
        action.target()
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn list_rules(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<Vec<Rule>> {
    let rows = sqlx::query_as!(
        RuleRow,
        "SELECT r.id, r.trigger_kind, r.n, r.action_kind, r.role_id, r.content, r.pattern, r.target
        FROM counting_rules r
        JOIN counting_channels c ON c.channel_id = r.channel_id
        WHERE r.channel_id = $1 AND c.guild_id = $2
        ORDER BY r.id",
        channel_id,
        guild_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().filter_map(RuleRow::into_rule).collect())
}

pub async fn remove_rule(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    id: i64,
) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let removed = sqlx::query!(
        "DELETE FROM counting_rules r USING counting_channels c
        WHERE r.id = $3 AND r.channel_id = $2 AND c.channel_id = r.channel_id AND c.guild_id = $1
        RETURNING r.action_kind, r.role_id",
        guild_id,
        channel_id,
        id
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(removed) = removed else {
        return Ok(false);
    };
    if removed.action_kind == "unique_role"
        && let Some(role_id) = removed.role_id
    {
        holders::release_if_unused(&mut tx, channel_id, role_id).await?;
    }
    tx.commit().await?;
    Ok(true)
}

pub async fn add_notification(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    user_id: i64,
    mode: NotifyMode,
    n: i64,
) -> Result<i64> {
    if mode == NotifyMode::Each && n < NOTIFY_EACH_MIN {
        return Err(CountingError::NotifyTooFrequent);
    }
    let mut tx = pool.begin().await?;
    let idx = sqlx::query_scalar!(
        "SELECT idx FROM counting_channels
        WHERE channel_id = $1 AND guild_id = $2 AND enabled FOR UPDATE",
        channel_id,
        guild_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    if n < 1 || (mode == NotifyMode::At && n <= idx) {
        return Err(CountingError::NotifyBehind);
    }
    let counts = sqlx::query!(
        r#"SELECT COUNT(*) FILTER (WHERE user_id = $2) AS "mine!", COUNT(*) AS "total!"
        FROM counting_notifications WHERE channel_id = $1"#,
        channel_id,
        user_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if counts.mine >= NOTIFY_USER_CAP {
        return Err(CountingError::NotifyLimit);
    }
    if counts.total >= NOTIFY_CHANNEL_CAP {
        return Err(CountingError::NotifyChannelFull);
    }
    let id = sqlx::query_scalar!(
        "INSERT INTO counting_notifications (channel_id, user_id, mode, n)
        VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING RETURNING id",
        channel_id,
        user_id,
        mode.as_db(),
        n
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotifyDuplicate)?;
    tx.commit().await?;
    Ok(id)
}

pub async fn list_notifications(
    pool: &PgPool,
    user_id: i64,
    guild_id: i64,
) -> Result<Vec<(i64, Notification)>> {
    let rows = sqlx::query!(
        "SELECT n.id, n.channel_id, n.user_id, n.mode, n.n
        FROM counting_notifications n
        JOIN counting_channels c ON c.channel_id = n.channel_id
        WHERE n.user_id = $1 AND c.guild_id = $2
        ORDER BY n.channel_id, n.id",
        user_id,
        guild_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let notification = NotificationRow {
                id: row.id,
                user_id: row.user_id,
                mode: row.mode,
                n: row.n,
            }
            .into_notification()?;
            Some((row.channel_id, notification))
        })
        .collect())
}

pub async fn remove_notification(
    pool: &PgPool,
    user_id: i64,
    id: i64,
) -> Result<Option<i64>> {
    let channel = sqlx::query_scalar!(
        "DELETE FROM counting_notifications WHERE id = $1 AND user_id = $2 RETURNING channel_id",
        id,
        user_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(channel)
}

pub async fn delete_fired_at(pool: &PgPool, ids: &[i64]) -> Result<Vec<i64>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let deleted = sqlx::query_scalar!(
        "DELETE FROM counting_notifications WHERE id = ANY($1) AND mode = 'at' RETURNING id",
        ids
    )
    .fetch_all(pool)
    .await?;
    Ok(deleted)
}

pub const POSITION_ROLE_CAP: i64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Liveboard {
    pub target_channel_id: i64,
    pub message_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PositionRole {
    pub role_id: i64,
    pub top_n: i16,
}

pub async fn liveboard(pool: &PgPool, channel_id: i64) -> Result<Option<Liveboard>> {
    let row = sqlx::query_as!(
        Liveboard,
        "SELECT target_channel_id, message_id FROM counting_liveboards WHERE channel_id = $1",
        channel_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn upsert_liveboard(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    target: i64,
) -> Result<Option<Liveboard>> {
    let mut tx = pool.begin().await?;
    sqlx::query_scalar!(
        "SELECT channel_id FROM counting_channels
        WHERE channel_id = $1 AND guild_id = $2 AND enabled FOR UPDATE",
        channel_id,
        guild_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    let old = sqlx::query_as!(
        Liveboard,
        "SELECT target_channel_id, message_id FROM counting_liveboards WHERE channel_id = $1",
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO counting_liveboards (channel_id, target_channel_id)
        VALUES ($1, $2)
        ON CONFLICT (channel_id) DO UPDATE SET
            target_channel_id = EXCLUDED.target_channel_id,
            message_id = CASE WHEN counting_liveboards.target_channel_id = EXCLUDED.target_channel_id
                THEN counting_liveboards.message_id END,
            updated_at = CASE WHEN counting_liveboards.target_channel_id = EXCLUDED.target_channel_id
                THEN counting_liveboards.updated_at END",
        channel_id,
        target
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(old)
}

pub async fn set_liveboard_message(
    pool: &PgPool,
    channel_id: i64,
    target: i64,
    message_id: i64,
) -> Result<()> {
    sqlx::query!(
        "UPDATE counting_liveboards SET message_id = $3, updated_at = now()
        WHERE channel_id = $1 AND target_channel_id = $2",
        channel_id,
        target,
        message_id
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_liveboard(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<Option<Liveboard>> {
    let old = sqlx::query_as!(
        Liveboard,
        "DELETE FROM counting_liveboards l USING counting_channels c
        WHERE l.channel_id = $2 AND c.channel_id = l.channel_id AND c.guild_id = $1
        RETURNING l.target_channel_id, l.message_id",
        guild_id,
        channel_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(old)
}

pub async fn add_position_role(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    role_id: i64,
    top_n: i16,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query_scalar!(
        "SELECT channel_id FROM counting_channels
        WHERE channel_id = $1 AND guild_id = $2 AND enabled FOR UPDATE",
        channel_id,
        guild_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    let others = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "count!" FROM counting_position_roles
        WHERE channel_id = $1 AND role_id <> $2"#,
        channel_id,
        role_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if others >= POSITION_ROLE_CAP {
        return Err(CountingError::PositionRoleLimit);
    }
    sqlx::query!(
        "INSERT INTO counting_position_roles (channel_id, role_id, top_n)
        VALUES ($1, $2, $3)
        ON CONFLICT (channel_id, role_id) DO UPDATE SET top_n = EXCLUDED.top_n",
        channel_id,
        role_id,
        top_n
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn remove_position_role(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    role_id: i64,
) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let removed = sqlx::query_scalar!(
        "DELETE FROM counting_position_roles p USING counting_channels c
        WHERE p.channel_id = $2 AND p.role_id = $3
            AND c.channel_id = p.channel_id AND c.guild_id = $1
        RETURNING p.role_id",
        guild_id,
        channel_id,
        role_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    if removed.is_none() {
        return Ok(false);
    }
    holders::release_if_unused(&mut tx, channel_id, role_id).await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn list_position_roles(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<Vec<PositionRole>> {
    let rows = sqlx::query_as!(
        PositionRole,
        "SELECT p.role_id, p.top_n FROM counting_position_roles p
        JOIN counting_channels c ON c.channel_id = p.channel_id
        WHERE p.channel_id = $2 AND c.guild_id = $1
        ORDER BY p.role_id",
        guild_id,
        channel_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}
