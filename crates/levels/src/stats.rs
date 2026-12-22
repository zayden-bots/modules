use async_trait::async_trait;
use contracts::levels::LEVEL_STAT;
use contracts::{ContractError, StatInfo, StatRef, StatSource};
use serenity::all::UserId;
use sqlx::PgConnection;
use zayden_core::{as_i64, as_u64};

static STATS: [StatInfo; 1] =
    [StatInfo { key: LEVEL_STAT, label: "Level", prefix: "Level ", suffix: "" }];

fn known(stat: &str) -> bool {
    STATS.iter().any(|info| info.key == stat)
}

/// Server levels, read from `guild_levels` rather than the stat ledger.
pub struct LevelsStats;

#[async_trait]
impl StatSource for LevelsStats {
    fn stats(&self) -> &'static [StatInfo] {
        &STATS
    }

    async fn value(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        user: UserId,
    ) -> Result<i64, ContractError> {
        if !known(of.stat) {
            return Ok(0);
        }
        let level = sqlx::query_scalar!(
            "SELECT level FROM guild_levels
            WHERE slot = $1 AND guild_id = $2 AND user_id = $3",
            of.slot.as_str(),
            as_i64(of.guild.get()),
            as_i64(user.get())
        )
        .fetch_optional(conn)
        .await?;
        Ok(level.map_or(0, i64::from))
    }

    async fn at_least(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        min: i64,
        after: i64,
        limit: i64,
    ) -> Result<Vec<(UserId, i64)>, ContractError> {
        if !known(of.stat) {
            return Ok(Vec::new());
        }
        let rows = sqlx::query!(
            "SELECT user_id, level FROM guild_levels
            WHERE slot = $1 AND guild_id = $2 AND level >= $3::bigint AND user_id > $4
            ORDER BY user_id
            LIMIT $5",
            of.slot.as_str(),
            as_i64(of.guild.get()),
            min,
            after,
            limit
        )
        .fetch_all(conn)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| (UserId::new(as_u64(row.user_id)), i64::from(row.level)))
            .collect())
    }
}
