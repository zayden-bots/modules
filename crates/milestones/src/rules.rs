use contracts::StatInfo;
use jiff::Timestamp;
use sqlx::{Connection, PgConnection, PgExecutor};
use zayden_app::applications::Slot;
use zayden_app::config::{Area, Shown, added, removed};
use zayden_app::mod_log::Editor;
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
    pub stat: &'a StatInfo,
    pub threshold: i64,
    pub role_id: i64,
    pub sticky: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Milestone<'a> {
    pub stat: &'a str,
    pub threshold: i64,
    /// Only the rule that gives this role.
    pub role: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Added {
    Saved(i64),
    Exists,
    Full,
}

#[must_use]
pub const fn goal(stat: &StatInfo, value: Option<i64>) -> Option<i64> {
    if stat.flag { Some(1) } else { value }
}

fn find<'a>(stats: &'a [StatInfo], stat: &str) -> Option<&'a StatInfo> {
    stats.iter().find(|info| info.key == stat)
}

#[must_use]
pub fn describe(stats: &[StatInfo], stat: &str, threshold: i64) -> String {
    find(stats, stat).map_or_else(
        || format!("{} {threshold}", Shown::code(stat)),
        |info| info.describe(threshold),
    )
}

pub(crate) const fn area(slot: Slot) -> Area {
    Area::new("Milestones").slot(slot)
}

fn rule_line(goal: &str, role: i64, kept: bool) -> String {
    let until = if kept { "" } else { ", until a higher one is reached" };
    format!("{goal} gives {}{until}", Shown::role(Some(role)))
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

pub async fn add(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    rule: &NewRule<'_>,
    by: Editor,
) -> sqlx::Result<Added> {
    let area = area(slot);
    let stat = rule.stat.key;
    let mut tx = conn.begin().await?;
    area.lock(&mut tx, guild).await?;
    lock_guild(&mut tx, guild).await?;

    let saved = sqlx::query!(
        r#"SELECT count(*) AS "count!",
                  COALESCE(bool_or(stat = $3 AND threshold = $4 AND role_id = $5), FALSE) AS "exists!"
           FROM milestone_rules WHERE guild_id = $1 AND slot = $2"#,
        guild,
        slot.as_str(),
        stat,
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
        stat,
        rule.threshold,
        rule.role_id,
        rule.sticky,
        by.user
    )
    .fetch_one(&mut *tx)
    .await?;
    sync(&mut tx, guild, slot, stat).await?;
    let goal = rule.stat.describe(rule.threshold);
    let kept = rule.sticky || rule.stat.flag;
    let line = added(rule_line(&goal, rule.role_id, kept));
    area.log(&mut tx, guild, by, &[line]).await?;
    tx.commit().await?;
    Ok(Added::Saved(id))
}

pub async fn remove(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    id: i64,
    stats: &[StatInfo],
    by: Editor,
) -> sqlx::Result<bool> {
    let area = area(slot);
    let mut tx = conn.begin().await?;
    area.lock(&mut tx, guild).await?;
    let rule = sqlx::query!(
        "DELETE FROM milestone_rules
         WHERE id = $1 AND guild_id = $2 AND slot = $3
         RETURNING stat, threshold, role_id, sticky",
        id,
        guild,
        slot.as_str()
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(rule) = rule else {
        return Ok(false);
    };
    release(&mut tx, guild, slot, id).await?;
    sync(&mut tx, guild, slot, &rule.stat).await?;
    let goal = describe(stats, &rule.stat, rule.threshold);
    let kept = rule.sticky || find(stats, &rule.stat).is_some_and(|info| info.flag);
    let line = removed(rule_line(&goal, rule.role_id, kept));
    area.log(&mut tx, guild, by, &[line]).await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn remove_at(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    at: Milestone<'_>,
    stats: &[StatInfo],
    by: Editor,
) -> sqlx::Result<usize> {
    let area = area(slot);
    let mut tx = conn.begin().await?;
    area.lock(&mut tx, guild).await?;
    let rules = sqlx::query!(
        "DELETE FROM milestone_rules
         WHERE guild_id = $1 AND slot = $2 AND stat = $3 AND threshold = $4
           AND ($5::bigint IS NULL OR role_id = $5)
         RETURNING id, role_id, sticky",
        guild,
        slot.as_str(),
        at.stat,
        at.threshold,
        at.role
    )
    .fetch_all(&mut *tx)
    .await?;
    if rules.is_empty() {
        return Ok(0);
    }
    for rule in &rules {
        release(&mut tx, guild, slot, rule.id).await?;
    }
    sync(&mut tx, guild, slot, at.stat).await?;
    let goal = describe(stats, at.stat, at.threshold);
    let flag = find(stats, at.stat).is_some_and(|info| info.flag);
    let lines: Vec<_> = rules
        .iter()
        .map(|rule| removed(rule_line(&goal, rule.role_id, rule.sticky || flag)))
        .collect();
    area.log(&mut tx, guild, by, &lines).await?;
    tx.commit().await?;
    Ok(rules.len())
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

async fn sync(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    stat: &str,
) -> sqlx::Result<()> {
    let payload = SyncPayload::all(guild, stat);
    tasks::queue_sync(conn, slot, &payload, Timestamp::now()).await
}
