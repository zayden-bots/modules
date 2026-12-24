use contracts::StatInfo;
use jiff::Timestamp;
use sqlx::{Connection, PgConnection, PgExecutor};
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_app::role_grants::{self, RuleRef, Source};

use crate::tasks::{self, SyncPayload};

pub const MAX_RULES: i64 = 25;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: i64,
    pub stat: String,
    pub threshold: i64,
    pub role_id: i64,
    /// Keep the role when a higher milestone on the same stat is reached.
    pub sticky: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct NewRule<'a> {
    pub stat: &'a str,
    pub threshold: i64,
    pub role_id: i64,
    pub sticky: bool,
    pub created_by: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Added {
    Saved(i64),
    Exists,
    Full,
}

/// What to save as a threshold: a yes/no stat is always reached at 1.
#[must_use]
pub const fn goal(stat: &StatInfo, value: Option<i64>) -> Option<i64> {
    if stat.flag { Some(1) } else { value }
}

pub async fn list(
    executor: impl PgExecutor<'_>,
    guild: i64,
    slot: Slot,
) -> sqlx::Result<Vec<Rule>> {
    sqlx::query_as!(
        Rule,
        "SELECT id, stat, threshold, role_id, sticky FROM milestone_rules
         WHERE guild_id = $1 AND slot = $2
         ORDER BY stat, threshold, id",
        guild,
        slot.as_str()
    )
    .fetch_all(executor)
    .await
}

/// Two additions at once must not both take the last place.
pub(crate) async fn lock_guild(
    conn: &mut PgConnection,
    guild: i64,
) -> sqlx::Result<()> {
    ensure_guild(&mut *conn, guild).await?;
    sqlx::query_scalar!(
        "SELECT id FROM guilds WHERE id = $1 FOR NO KEY UPDATE",
        guild
    )
    .fetch_one(conn)
    .await?;
    Ok(())
}

/// Saves a rule and queues the roles for members who already reached it. The caller
/// has checked the role and the stat.
pub async fn add(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    rule: &NewRule<'_>,
) -> sqlx::Result<Added> {
    let mut tx = conn.begin().await?;
    lock_guild(&mut tx, guild).await?;

    let saved = sqlx::query!(
        r#"SELECT count(*) AS "count!",
                  COALESCE(bool_or(stat = $3 AND threshold = $4 AND role_id = $5), FALSE) AS "exists!"
           FROM milestone_rules WHERE guild_id = $1 AND slot = $2"#,
        guild,
        slot.as_str(),
        rule.stat,
        rule.threshold,
        rule.role_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if saved.exists {
        return Ok(Added::Exists);
    }
    if saved.count >= MAX_RULES {
        return Ok(Added::Full);
    }

    let id = sqlx::query_scalar!(
        "INSERT INTO milestone_rules
             (guild_id, slot, stat, threshold, role_id, sticky, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         RETURNING id",
        guild,
        slot.as_str(),
        rule.stat,
        rule.threshold,
        rule.role_id,
        rule.sticky,
        rule.created_by
    )
    .fetch_one(&mut *tx)
    .await?;
    sync(&mut tx, guild, slot, rule.stat).await?;
    tx.commit().await?;
    Ok(Added::Saved(id))
}

pub async fn remove(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    id: i64,
) -> sqlx::Result<bool> {
    let mut tx = conn.begin().await?;
    let stat = sqlx::query_scalar!(
        "DELETE FROM milestone_rules
         WHERE id = $1 AND guild_id = $2 AND slot = $3
         RETURNING stat",
        id,
        guild,
        slot.as_str()
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(stat) = stat else {
        return Ok(false);
    };
    release(&mut tx, guild, slot, id).await?;
    sync(&mut tx, guild, slot, &stat).await?;
    tx.commit().await?;
    Ok(true)
}

/// Removes the rules at one milestone, or only the one that gives `role`.
pub async fn remove_at(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    stat: &str,
    threshold: i64,
    role: Option<i64>,
) -> sqlx::Result<usize> {
    let mut tx = conn.begin().await?;
    let ids = sqlx::query_scalar!(
        "DELETE FROM milestone_rules
         WHERE guild_id = $1 AND slot = $2 AND stat = $3 AND threshold = $4
           AND ($5::bigint IS NULL OR role_id = $5)
         RETURNING id",
        guild,
        slot.as_str(),
        stat,
        threshold,
        role
    )
    .fetch_all(&mut *tx)
    .await?;
    if ids.is_empty() {
        return Ok(0);
    }
    for id in &ids {
        release(&mut tx, guild, slot, *id).await?;
    }
    sync(&mut tx, guild, slot, stat).await?;
    tx.commit().await?;
    Ok(ids.len())
}

async fn release(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    id: i64,
) -> sqlx::Result<()> {
    let rule = id.to_string();
    let rule = RuleRef { guild, slot, source: Source::Milestone, rule: &rule };
    role_grants::release(conn, rule).await?;
    Ok(())
}

/// Removing a rule can give back a lower role that it had replaced.
async fn sync(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    stat: &str,
) -> sqlx::Result<()> {
    let payload = SyncPayload::all(guild, stat);
    tasks::queue_sync(conn, slot, &payload, Timestamp::now()).await
}
