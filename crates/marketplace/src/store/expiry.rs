use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx;
use sqlx::{PgConnection, PgExecutor};
use zayden_app::applications::Slot;

use super::listings::{CloseReason, Listing, close, lock};
use super::stored;
use crate::ID;

/// How long a post stays up after the last sign of its owner.
const STAYS: SignedDuration = SignedDuration::from_hours(30 * 24);
/// How long before the end the owner is asked, and the least time to answer.
const ASK_BEFORE: SignedDuration = SignedDuration::from_hours(3 * 24);
/// What is left once the module is back on. Longer than `ASK_BEFORE`, so nobody is
/// asked while it is off.
const HOLD: SignedDuration = SignedDuration::from_hours(7 * 24 + 1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Due {
    pub listing: i64,
    pub guild: i64,
    pub slot: Slot,
}

pub async fn due(executor: impl PgExecutor<'_>) -> sqlx::Result<Vec<Due>> {
    let rows = sqlx::query!(
        "SELECT id, guild_id, slot FROM market_listings
         WHERE status = 'open' AND thread_id IS NOT NULL
             AND expires_at <= now() + make_interval(secs => $1)
             AND (asked_at IS NULL OR expires_at <= now())
         ORDER BY guild_id, slot, id",
        ASK_BEFORE.as_secs_f64()
    )
    .fetch_all(executor)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(Due {
                listing: row.id,
                guild: row.guild_id,
                slot: stored(row.slot.parse::<Slot>().ok(), "slot")?,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Renewal {
    NotDue,
    /// Holds the time by which the owner has to answer.
    Ask(Timestamp),
    Expire,
}

pub async fn renewal(
    executor: impl PgExecutor<'_>,
    listing: i64,
) -> sqlx::Result<Renewal> {
    let row = sqlx::query!(
        r#"SELECT asked_at IS NOT NULL AS "asked!", expires_at <= now() AS "over!",
                  greatest(expires_at, now() + make_interval(secs => $2))
                      AS "until!: jiff_sqlx::Timestamp"
           FROM market_listings
           WHERE id = $1 AND status = 'open' AND thread_id IS NOT NULL
               AND expires_at <= now() + make_interval(secs => $2)"#,
        listing,
        ASK_BEFORE.as_secs_f64()
    )
    .fetch_optional(executor)
    .await?;
    Ok(match row {
        Some(row) if !row.asked => Renewal::Ask(row.until.to_jiff()),
        Some(row) if row.over => Renewal::Expire,
        Some(_) | None => Renewal::NotDue,
    })
}

#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because TIMESTAMPTZ has no built-in jiff mapping"
)]
pub async fn asked(
    executor: impl PgExecutor<'_>,
    listing: i64,
    until: Timestamp,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE market_listings SET asked_at = now(), expires_at = $2
         WHERE id = $1 AND status = 'open' AND asked_at IS NULL
             AND expires_at <= $2",
        listing,
        until.to_sqlx() as jiff_sqlx::Timestamp
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn renew(
    executor: impl PgExecutor<'_>,
    listing: i64,
) -> sqlx::Result<Option<Timestamp>> {
    let until = sqlx::query_scalar!(
        r#"UPDATE market_listings
           SET expires_at = now() + make_interval(secs => $2), asked_at = NULL
           WHERE id = $1 AND status IN ('open', 'pending')
           RETURNING expires_at AS "until: jiff_sqlx::Timestamp""#,
        listing,
        STAYS.as_secs_f64()
    )
    .fetch_optional(executor)
    .await?;
    Ok(until.map(jiff_sqlx::Timestamp::to_jiff))
}

#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because TIMESTAMPTZ has no built-in jiff mapping"
)]
pub async fn wrote(
    executor: impl PgExecutor<'_>,
    thread: i64,
    author: i64,
    at: Timestamp,
) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE market_listings
         SET expires_at = $3::timestamptz + make_interval(secs => $4), asked_at = NULL
         WHERE thread_id = $1 AND owner_id = $2 AND status IN ('open', 'pending')
             AND expires_at < $3::timestamptz + make_interval(secs => $4)",
        thread,
        author,
        at.to_sqlx() as jiff_sqlx::Timestamp,
        STAYS.as_secs_f64()
    )
    .execute(executor)
    .await?;
    Ok(())
}

pub async fn expire(
    conn: &mut PgConnection,
    listing: i64,
) -> sqlx::Result<Option<Listing>> {
    // The owner may be renewing it right now.
    if lock(&mut *conn, listing).await?.is_none()
        || renewal(&mut *conn, listing).await? != Renewal::Expire
    {
        return Ok(None);
    }
    close(conn, listing, CloseReason::Expired).await
}

pub async fn hold_posts(executor: impl PgExecutor<'_>) -> sqlx::Result<u64> {
    let result = sqlx::query!(
        // Waiting for one while it has others could block who closes them all.
        "UPDATE market_listings
         SET expires_at = now() + make_interval(secs => $1), asked_at = NULL
         WHERE id IN (
             SELECT l.id FROM market_listings l
             JOIN guild_slot_modules m
                 ON m.guild_id = l.guild_id AND m.slot = l.slot
             WHERE l.status = 'open'
                 AND l.expires_at < now() + make_interval(secs => $1)
                 AND m.module = $2 AND NOT m.enabled
             FOR UPDATE OF l SKIP LOCKED)",
        HOLD.as_secs_f64(),
        ID
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}
