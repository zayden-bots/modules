use std::sync::atomic::{AtomicU64, Ordering};

use contracts::StatRef;
use serde::de::DeserializeOwned;
use sqlx::PgPool;
use zayden_app::stats::{self, Bump, StatDef};
use zayden_core::as_i64;

/// Each call counts.
fn next_key() -> String {
    static KEYS: AtomicU64 = AtomicU64::new(0);
    format!("score:{}", KEYS.fetch_add(1, Ordering::Relaxed))
}

pub(crate) async fn score(
    pool: &PgPool,
    of: StatRef<'static>,
    user: i64,
    amount: i64,
) -> sqlx::Result<()> {
    let bump = Bump { user, stat: StatDef::counter(of.stat), amount };
    let mut conn = pool.acquire().await?;
    let guild = Some(as_i64(of.guild.get()));
    stats::bump(&mut conn, of.slot, guild, &next_key(), &[bump]).await?;
    Ok(())
}

/// Removes the queued tasks of one kind, as the poller does once they have run, and
/// returns each payload with its `run_at` in microseconds.
pub(crate) async fn take_tasks<T: DeserializeOwned>(
    pool: &PgPool,
    kind: &str,
) -> sqlx::Result<Vec<(T, i64)>> {
    let rows = sqlx::query!(
        r#"WITH taken AS (
               DELETE FROM scheduled_tasks WHERE kind = $1 RETURNING key, payload, run_at
           )
           SELECT payload AS "payload!",
                  (extract(epoch FROM run_at) * 1000000)::bigint AS "run_at!"
           FROM taken ORDER BY key"#,
        kind
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|row| {
            serde_json::from_value(row.payload)
                .map(|payload| (payload, row.run_at))
                .map_err(|e| sqlx::Error::Decode(Box::new(e)))
        })
        .collect()
}
