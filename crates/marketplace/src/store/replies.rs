use sqlx::PgExecutor;
use zayden_app::applications::Slot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reachable {
    pub listing: i64,
    pub thread: i64,
    pub owner: i64,
    /// `false` for a closed post that waits for the answer to a trade.
    pub live: bool,
    pub screened_to: i64,
}

pub async fn reachable(
    executor: impl PgExecutor<'_>,
    guild: i64,
    slot: Slot,
) -> sqlx::Result<Vec<Reachable>> {
    sqlx::query_as!(
        Reachable,
        r#"SELECT id AS listing, thread_id AS "thread!", owner_id AS owner,
                  status <> 'closed' AS "live!",
                  coalesce(screened_to, thread_id) AS "screened_to!"
           FROM market_listings l
           WHERE guild_id = $1 AND slot = $2 AND thread_id IS NOT NULL
               AND (status IN ('open', 'pending') OR EXISTS (
                   SELECT 1 FROM market_trades t
                   WHERE t.listing_id = l.id AND t.status = 'waiting'))
           ORDER BY id"#,
        guild,
        slot.as_str()
    )
    .fetch_all(executor)
    .await
}

pub async fn screened(
    executor: impl PgExecutor<'_>,
    thread: i64,
    message: i64,
) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE market_listings SET screened_to = $2
         WHERE thread_id = $1 AND (screened_to IS NULL OR screened_to < $2)",
        thread,
        message
    )
    .execute(executor)
    .await?;
    Ok(())
}
