use async_trait::async_trait;
use contracts::{ContractError, Projection, StatDef};
use jiff::civil::Date;
use jiff_sqlx::ToSqlx;
use sqlx::PgConnection;
use zayden_app::ledger;

pub(crate) const COUNTS: StatDef = StatDef::counter("counting.counts");
pub(crate) const RANKED: StatDef = StatDef::counter("counting.ranked");

/// `counting_user_stats` and `counting_monthly`, from the counts per channel.
pub struct CountingProjection;

#[async_trait]
impl Projection for CountingProjection {
    fn name(&self) -> &'static str {
        "counting"
    }

    fn stats(&self) -> &'static [&'static str] {
        &[COUNTS.key, RANKED.key]
    }

    async fn rebuild(&self, conn: &mut PgConnection) -> Result<u64, ContractError> {
        // Counting also locks single rows of these before it writes, in this order.
        sqlx::query!(
            "LOCK TABLE counting_channels, counting_user_stats, counting_monthly
            IN EXCLUSIVE MODE"
        )
        .execute(&mut *conn)
        .await?;
        let mut rows = totals(&mut *conn).await?;
        if let Some(since) = ledger::first_full_day(&mut *conn).await? {
            rows += months(conn, since).await?;
        }
        Ok(rows)
    }
}

async fn totals(conn: &mut PgConnection) -> sqlx::Result<u64> {
    let result = sqlx::query!(
        "INSERT INTO counting_user_stats AS s (channel_id, user_id, guild_id, correct, ranked)
        SELECT channel_id, user_id, COALESCE(e.guild_id, h.guild_id), COALESCE(e.correct, 0), COALESCE(e.ranked, 0)
        FROM (
            SELECT channel_id, user_id, guild_id,
                   COALESCE(sum(value) FILTER (WHERE stat = 'counting.counts'), 0)::bigint AS correct,
                   COALESCE(sum(value) FILTER (WHERE stat = 'counting.ranked'), 0)::bigint AS ranked
            FROM activity_days
            WHERE stat IN ('counting.counts', 'counting.ranked')
            GROUP BY channel_id, user_id, guild_id
        ) e
        FULL JOIN counting_user_stats h USING (channel_id, user_id)
        ON CONFLICT (channel_id, user_id) DO UPDATE
        SET correct = EXCLUDED.correct, ranked = EXCLUDED.ranked
        WHERE (s.correct, s.ranked) <> (EXCLUDED.correct, EXCLUDED.ranked)"
    )
    .execute(conn)
    .await?;
    Ok(result.rows_affected())
}

/// Months that began before `since` keep what they have: the ledger only saw part of
/// them.
#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
)]
async fn months(conn: &mut PgConnection, since: Date) -> sqlx::Result<u64> {
    let result = sqlx::query!(
        "INSERT INTO counting_monthly AS m (channel_id, month, user_id, guild_id, correct, ranked)
        SELECT channel_id, month, user_id, COALESCE(e.guild_id, h.guild_id), COALESCE(e.correct, 0), COALESCE(e.ranked, 0)
        FROM (
            SELECT channel_id, date_trunc('month', day)::date AS month, user_id, guild_id,
                   COALESCE(sum(value) FILTER (WHERE stat = 'counting.counts'), 0)::bigint AS correct,
                   COALESCE(sum(value) FILTER (WHERE stat = 'counting.ranked'), 0)::bigint AS ranked
            FROM activity_days
            WHERE stat IN ('counting.counts', 'counting.ranked') AND isfinite(day)
                AND date_trunc('month', day)::date >= $1::date
            GROUP BY channel_id, date_trunc('month', day), user_id, guild_id
        ) e
        FULL JOIN (SELECT channel_id, month, user_id, guild_id FROM counting_monthly WHERE month >= $1::date) h USING (channel_id, month, user_id)
        ON CONFLICT (channel_id, month, user_id) DO UPDATE
        SET correct = EXCLUDED.correct, ranked = EXCLUDED.ranked
        WHERE (m.correct, m.ranked) <> (EXCLUDED.correct, EXCLUDED.ranked)",
        since.to_sqlx() as jiff_sqlx::Date
    )
    .execute(conn)
    .await?;
    Ok(result.rows_affected())
}
