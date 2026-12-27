use jiff::{SignedDuration, Timestamp};
use sqlx::PgExecutor;

/// Several edits in a row then cost one message.
const SETTLE: SignedDuration = SignedDuration::from_mins(10);
const TELL_EVERY: SignedDuration = SignedDuration::from_hours(24);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Behind {
    pub user: i64,
    pub price: String,
}

pub async fn behind(
    executor: impl PgExecutor<'_>,
    listing: i64,
) -> sqlx::Result<Vec<Behind>> {
    sqlx::query_as!(
        Behind,
        r#"SELECT i.user_id AS "user", i.price AS "price!"
           FROM market_interest i
           JOIN market_listings l ON l.id = i.listing_id
           WHERE i.listing_id = $1 AND i.price <> l.price
               AND NOT EXISTS (
                   SELECT 1 FROM market_trades t
                   WHERE t.listing_id = i.listing_id AND t.partner_id = i.user_id
                       AND t.status IN ('waiting', 'confirmed'))
           ORDER BY i.created_at, i.user_id"#,
        listing
    )
    .fetch_all(executor)
    .await
}

pub async fn heard(
    executor: impl PgExecutor<'_>,
    listing: i64,
    member: &Behind,
    price: &str,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE market_interest SET price = $4
         WHERE listing_id = $1 AND user_id = $2 AND price = $3",
        listing,
        member.user,
        member.price,
        price
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn told(executor: impl PgExecutor<'_>, listing: i64) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE market_listings SET price_told_at = now() WHERE id = $1",
        listing
    )
    .execute(executor)
    .await?;
    Ok(())
}

pub(super) async fn tell_at(
    executor: impl PgExecutor<'_>,
    listing: i64,
) -> sqlx::Result<Timestamp> {
    let at = sqlx::query_scalar!(
        r#"SELECT greatest(
               now() + make_interval(secs => $2),
               price_told_at + make_interval(secs => $3)
           ) AS "at!: jiff_sqlx::Timestamp"
           FROM market_listings WHERE id = $1"#,
        listing,
        SETTLE.as_secs_f64(),
        TELL_EVERY.as_secs_f64()
    )
    .fetch_one(executor)
    .await?;
    Ok(at.to_jiff())
}
