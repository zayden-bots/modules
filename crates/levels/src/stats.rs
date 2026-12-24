use async_trait::async_trait;
use contracts::levels::LEVEL_STAT;
use contracts::{
    ContractError,
    LedgerStats,
    LevelReader,
    StatInfo,
    StatRef,
    StatSource,
};
use serenity::all::UserId;
use sqlx::PgConnection;
use zayden_core::{as_i64, as_u64};

use crate::LevelsReader;
use crate::voice::VOICE;

static STATS: [StatInfo; 2] = [
    StatInfo {
        key: LEVEL_STAT,
        label: "Level",
        prefix: "Level ",
        suffix: "",
        flag: false,
    },
    StatInfo {
        key: VOICE.key,
        label: "Voice minutes",
        prefix: "",
        suffix: " voice minutes",
        flag: false,
    },
];

static LEDGER: LedgerStats = LedgerStats(&STATS);

/// Server levels, read from `guild_levels`, and voice minutes from the stat ledger.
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
        if of.stat == VOICE.key {
            return LEDGER.value(conn, of, user).await;
        }
        if of.stat != LEVEL_STAT {
            return Ok(0);
        }
        let level = LevelsReader.guild_level(conn, of.slot, of.guild, user).await?;
        Ok(i64::from(level))
    }

    async fn at_least(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        min: i64,
        after: i64,
        limit: i64,
    ) -> Result<Vec<(UserId, i64)>, ContractError> {
        if of.stat == VOICE.key {
            return LEDGER.at_least(conn, of, min, after, limit).await;
        }
        if of.stat != LEVEL_STAT {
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
