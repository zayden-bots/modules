use async_trait::async_trait;
use contracts::{ContractError, Projection, StatDef};
use sqlx::PgConnection;

pub(crate) const GIVEN: StatDef = StatDef::counter("gold_star.given");
pub(crate) const RECEIVED: StatDef = StatDef::counter("gold_star.received");

/// The stars given and received in `gold_stars`. The stars someone holds are a
/// balance, not a total.
pub struct GoldStarProjection;

#[async_trait]
impl Projection for GoldStarProjection {
    fn name(&self) -> &'static str {
        "gold_stars"
    }

    fn stats(&self) -> &'static [&'static str] {
        &[GIVEN.key, RECEIVED.key]
    }

    async fn rebuild(&self, conn: &mut PgConnection) -> Result<u64, ContractError> {
        sqlx::query!("LOCK TABLE gold_stars IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *conn)
            .await?;
        let result = sqlx::query!(
            "INSERT INTO gold_stars AS g (slot, id, given_stars, received_stars, last_free_star)
            SELECT slot, id, COALESCE(e.given, 0), COALESCE(e.received, 0), to_timestamp(0)
            FROM (
                SELECT slot, user_id AS id,
                       COALESCE(sum(value) FILTER (WHERE stat = 'gold_star.given'), 0)::int AS given,
                       COALESCE(sum(value) FILTER (WHERE stat = 'gold_star.received'), 0)::int AS received
                FROM activity_days
                WHERE stat IN ('gold_star.given', 'gold_star.received')
                GROUP BY slot, user_id
            ) e
            FULL JOIN gold_stars h USING (slot, id)
            ON CONFLICT (slot, id) DO UPDATE
            SET given_stars = EXCLUDED.given_stars, received_stars = EXCLUDED.received_stars
            WHERE (g.given_stars, g.received_stars) <> (EXCLUDED.given_stars, EXCLUDED.received_stars)"
        )
        .execute(conn)
        .await?;
        Ok(result.rows_affected())
    }
}
