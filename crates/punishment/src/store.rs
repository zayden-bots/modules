use std::collections::HashMap;
use std::time::Duration;

use jiff::Timestamp;
use jiff_sqlx::ToSqlx;
use serenity::all::MessageId;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_core::{as_u64, serenity_to_jiff};

use crate::error::{PunishmentError, Result};
use crate::lines::{Verdict, judge};

const REPORT_BATCH: i64 = 25;

#[derive(Debug, Clone, Copy)]
pub struct NewLines<'a> {
    pub slot: Slot,
    pub guild_id: i64,
    pub user_id: i64,
    pub issuer_id: i64,
    pub line: &'a str,
    pub times: i32,
    pub reason: Option<&'a str>,
    pub due_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Punishment {
    pub id: i64,
    pub user_id: i64,
    pub issuer_id: i64,
    pub reason: Option<String>,
    pub thread_id: Option<i64>,
    pub card_message_id: Option<i64>,
    pub due_at: Timestamp,
    pub line: String,
    pub target: i32,
    pub done: i32,
}

struct Row {
    id: i64,
    user_id: i64,
    issuer_id: i64,
    reason: Option<String>,
    thread_id: Option<i64>,
    card_message_id: Option<i64>,
    due_at: jiff_sqlx::Timestamp,
    line: String,
    target: i32,
    done: i32,
}

impl From<Row> for Punishment {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            user_id: row.user_id,
            issuer_id: row.issuer_id,
            reason: row.reason,
            thread_id: row.thread_id,
            card_message_id: row.card_message_id,
            due_at: row.due_at.to_jiff(),
            line: row.line,
            target: row.target,
            done: row.done,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Attempt<'a> {
    pub thread_id: i64,
    pub user_id: i64,
    pub message_id: i64,
    pub text: &'a str,
    pub pasted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recorded {
    pub id: i64,
    pub verdict: Verdict,
    pub done: i32,
    pub target: i32,
}

impl Recorded {
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.done >= self.target
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Missed,
    Cancelled,
}

impl Outcome {
    fn parse(status: &str) -> Self {
        match status {
            "completed" => Self::Completed,
            "missed" => Self::Missed,
            _ => Self::Cancelled,
        }
    }
}

/// An ended punishment whose result is still owed to the issuer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub id: i64,
    pub guild_id: i64,
    pub user_id: i64,
    pub issuer_id: i64,
    pub thread_id: Option<i64>,
    pub outcome: Outcome,
    pub ended_at: Timestamp,
    pub target: i32,
    pub done: i32,
    pub pasted: i32,
}

pub async fn create(pool: &PgPool, new: &NewLines<'_>) -> Result<i64> {
    let mut tx = pool.begin().await?;
    ensure_guild(&mut *tx, new.guild_id).await?;

    #[expect(
        trivial_casts,
        reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because TIMESTAMPTZ has no built-in jiff mapping"
    )]
    let id = sqlx::query_scalar!(
        "INSERT INTO punishments
            (slot, guild_id, user_id, issuer_id, kind, reason, due_at)
        VALUES ($1, $2, $3, $4, 'lines', $5, $6)
        ON CONFLICT (slot, guild_id, user_id) WHERE status = 'active' DO NOTHING
        RETURNING id",
        new.slot.as_str(),
        new.guild_id,
        new.user_id,
        new.issuer_id,
        new.reason,
        new.due_at.to_sqlx() as jiff_sqlx::Timestamp
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(PunishmentError::AlreadyActive)?;

    sqlx::query!(
        "INSERT INTO punishment_lines (punishment_id, line, target)
        VALUES ($1, $2, $3)",
        id,
        new.line,
        new.times
    )
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(id)
}

pub async fn set_thread(pool: &PgPool, id: i64, thread_id: i64) -> Result<()> {
    sqlx::query!(
        "UPDATE punishments SET thread_id = $2 WHERE id = $1",
        id,
        thread_id
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_card(pool: &PgPool, id: i64, message_id: i64) -> Result<()> {
    sqlx::query!(
        "UPDATE punishments SET card_message_id = $2 WHERE id = $1",
        id,
        message_id
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Removes a punishment that never got as far as its thread.
pub async fn discard(pool: &PgPool, id: i64) -> Result<()> {
    sqlx::query!("DELETE FROM punishments WHERE id = $1", id).execute(pool).await?;
    Ok(())
}

pub async fn get(pool: &PgPool, id: i64) -> Result<Option<Punishment>> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT
            p.id,
            p.user_id,
            p.issuer_id,
            p.reason,
            p.thread_id,
            p.card_message_id,
            p.due_at AS "due_at: jiff_sqlx::Timestamp",
            l.line,
            l.target,
            l.done
        FROM punishments p
        JOIN punishment_lines l ON l.punishment_id = p.id
        WHERE p.id = $1"#,
        id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(Punishment::from))
}

pub async fn active_for(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    user_id: i64,
) -> Result<Option<Punishment>> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT
            p.id,
            p.user_id,
            p.issuer_id,
            p.reason,
            p.thread_id,
            p.card_message_id,
            p.due_at AS "due_at: jiff_sqlx::Timestamp",
            l.line,
            l.target,
            l.done
        FROM punishments p
        JOIN punishment_lines l ON l.punishment_id = p.id
        WHERE p.guild_id = $1 AND p.slot = $2 AND p.user_id = $3
            AND p.status = 'active'"#,
        guild_id,
        slot.as_str(),
        user_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(Punishment::from))
}

pub async fn active_threads(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
) -> Result<HashMap<i64, i64>> {
    let rows = sqlx::query!(
        r#"SELECT thread_id AS "thread_id!", user_id
        FROM punishments
        WHERE guild_id = $1 AND slot = $2 AND status = 'active'
            AND thread_id IS NOT NULL"#,
        guild_id,
        slot.as_str()
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.thread_id, row.user_id)).collect())
}

/// `None` when nothing is active there, or the message is chat or a repeat.
pub async fn record(
    pool: &PgPool,
    attempt: &Attempt<'_>,
) -> Result<Option<Recorded>> {
    let mut tx = pool.begin().await?;

    let Some(row) = sqlx::query!(
        r#"SELECT
            p.id,
            p.created_at AS "created_at: jiff_sqlx::Timestamp",
            l.line,
            l.target,
            l.done,
            l.last_message_id
        FROM punishments p
        JOIN punishment_lines l ON l.punishment_id = p.id
        WHERE p.thread_id = $1 AND p.user_id = $2 AND p.status = 'active'
        FOR UPDATE"#,
        attempt.thread_id,
        attempt.user_id
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(None);
    };
    if row.last_message_id.is_some_and(|last| last >= attempt.message_id) {
        return Ok(None);
    }

    let previous =
        row.last_message_id.map_or_else(|| row.created_at.to_jiff(), sent_at);
    let since =
        Duration::try_from(sent_at(attempt.message_id).duration_since(previous))
            .unwrap_or_default();
    let verdict = judge(&row.line, row.done + 1, attempt.text, since);

    let done = match verdict {
        Verdict::Chat => return Ok(None),
        Verdict::Counted => {
            sqlx::query!(
                "UPDATE punishment_lines SET
                    done = done + 1,
                    pasted = pasted + $2,
                    last_message_id = $3
                WHERE punishment_id = $1",
                row.id,
                i32::from(attempt.pasted),
                attempt.message_id
            )
            .execute(&mut *tx)
            .await?;
            row.done + 1
        },
        Verdict::WrongNumber | Verdict::WrongText | Verdict::TooFast => row.done,
    };

    let recorded = Recorded { id: row.id, verdict, done, target: row.target };
    if recorded.is_finished() {
        sqlx::query!(
            "UPDATE punishments SET
                status = 'completed', ended_at = now(), report_at = now()
            WHERE id = $1",
            row.id
        )
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(Some(recorded))
}

/// `false` when it had already ended. `report` tells the issuer about it.
pub async fn cancel(pool: &PgPool, id: i64, report: bool) -> Result<bool> {
    let result = sqlx::query!(
        "UPDATE punishments SET
            status = 'cancelled',
            ended_at = now(),
            report_at = CASE WHEN $2::boolean THEN now() END
        WHERE id = $1 AND status = 'active'",
        id,
        report
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Ends the punishment whose thread was deleted.
pub async fn cancel_thread(pool: &PgPool, thread_id: i64) -> Result<bool> {
    let result = sqlx::query!(
        "UPDATE punishments SET
            status = 'cancelled',
            ended_at = now(),
            report_at = now(),
            thread_id = NULL
        WHERE thread_id = $1 AND status = 'active'",
        thread_id
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Ends what is overdue in the guilds this application serves; returns those guilds.
pub async fn expire_due(
    pool: &PgPool,
    slot: Slot,
    application_id: i64,
) -> Result<Vec<i64>> {
    let guilds = sqlx::query_scalar!(
        "UPDATE punishments p SET
            status = 'missed', ended_at = now(), report_at = now()
        WHERE p.status = 'active'
            AND p.due_at <= now()
            AND p.slot = $1
            AND serving_application(p.guild_id, $1) = $2
            AND NOT EXISTS (
                SELECT 1 FROM guild_slot_modules m
                WHERE m.guild_id = p.guild_id AND m.slot = $1
                    AND m.module = 'punishment' AND NOT m.enabled
            )
        RETURNING p.guild_id",
        slot.as_str(),
        application_id
    )
    .fetch_all(pool)
    .await?;
    Ok(guilds)
}

/// Leases each report for five minutes, so a failed or interrupted one is retried.
pub async fn claim_reports(
    pool: &PgPool,
    slot: Slot,
    application_id: i64,
    only: Option<i64>,
) -> Result<Vec<Report>> {
    let rows = sqlx::query!(
        r#"WITH claimed AS (
            UPDATE punishments SET report_at = now() + interval '5 minutes'
            WHERE id IN (
                SELECT p.id FROM punishments p
                WHERE p.report_at <= now()
                    AND p.slot = $1
                    AND serving_application(p.guild_id, $1) = $2
                    AND ($3::bigint IS NULL OR p.id = $3)
                ORDER BY p.report_at
                LIMIT $4
                FOR UPDATE SKIP LOCKED
            )
            RETURNING id, guild_id, user_id, issuer_id, thread_id, status, ended_at
        )
        SELECT
            c.id AS "id!",
            c.guild_id AS "guild_id!",
            c.user_id AS "user_id!",
            c.issuer_id AS "issuer_id!",
            c.thread_id,
            c.status AS "status!",
            c.ended_at AS "ended_at!: jiff_sqlx::Timestamp",
            l.target,
            l.done,
            l.pasted
        FROM claimed c
        JOIN punishment_lines l ON l.punishment_id = c.id"#,
        slot.as_str(),
        application_id,
        only,
        REPORT_BATCH
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| Report {
            id: row.id,
            guild_id: row.guild_id,
            user_id: row.user_id,
            issuer_id: row.issuer_id,
            thread_id: row.thread_id,
            outcome: Outcome::parse(&row.status),
            ended_at: row.ended_at.to_jiff(),
            target: row.target,
            done: row.done,
            pasted: row.pasted,
        })
        .collect())
}

pub async fn finish_report(pool: &PgPool, id: i64) -> Result<()> {
    sqlx::query!("UPDATE punishments SET report_at = NULL WHERE id = $1", id)
        .execute(pool)
        .await?;
    Ok(())
}

fn sent_at(message_id: i64) -> Timestamp {
    serenity_to_jiff(&MessageId::new(as_u64(message_id)).created_at())
        .unwrap_or(Timestamp::UNIX_EPOCH)
}
