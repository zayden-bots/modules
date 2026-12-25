use async_trait::async_trait;
use contracts::levels::level_for_total;
use contracts::{ContractError, Projection, StatDef};
use sqlx::PgConnection;

pub(crate) const XP: StatDef = StatDef::counter("levels.xp");
pub(crate) const MESSAGES: StatDef = StatDef::counter("levels.messages");

/// `guild_levels`. XP kept in `level_carryover` isn't in the ledger; it only counts
/// towards global levels.
pub struct LevelsProjection;

#[async_trait]
impl Projection for LevelsProjection {
    fn name(&self) -> &'static str {
        "guild_levels"
    }

    fn stats(&self) -> &'static [&'static str] {
        &[XP.key, MESSAGES.key]
    }

    /// A row the ledger doesn't know goes to 0. Deleting it would move its XP to
    /// `level_carryover`.
    async fn rebuild(&self, conn: &mut PgConnection) -> Result<u64, ContractError> {
        sqlx::query!("LOCK TABLE guild_levels IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *conn)
            .await?;
        let found = sqlx::query!(
            r#"SELECT slot AS "slot!", guild_id AS "guild_id!", user_id AS "user_id!",
                   COALESCE(e.xp, 0) AS "total_xp!", COALESCE(e.messages, 0) AS "messages!",
                   l.total_xp AS "held_total?", l.message_count AS "held_messages?",
                   l.level AS "held_level?", l.xp::bigint AS "held_xp?"
            FROM (
                SELECT slot, guild_id, user_id,
                       COALESCE(sum(value) FILTER (WHERE stat = 'levels.xp'), 0)::bigint AS xp,
                       COALESCE(sum(value) FILTER (WHERE stat = 'levels.messages'), 0)::bigint AS messages
                FROM activity_days WHERE stat IN ('levels.xp', 'levels.messages')
                GROUP BY slot, guild_id, user_id
            ) e
            FULL JOIN guild_levels l USING (slot, guild_id, user_id)"#
        )
        .fetch_all(&mut *conn)
        .await?;

        let mut rows = 0;
        for row in found {
            let (level, xp) = level_for_total(row.total_xp);
            let held =
                (row.held_total, row.held_messages, row.held_level, row.held_xp);
            if held
                == (Some(row.total_xp), Some(row.messages), Some(level), Some(xp))
            {
                continue;
            }
            let result = sqlx::query!(
                "INSERT INTO guild_levels AS l
                    (slot, guild_id, user_id, total_xp, message_count, level, xp)
                VALUES ($1, $2, $3, $4, $5, $6, $7::bigint)
                ON CONFLICT (slot, guild_id, user_id) DO UPDATE
                SET total_xp = EXCLUDED.total_xp, message_count = EXCLUDED.message_count,
                    level = EXCLUDED.level, xp = EXCLUDED.xp",
                row.slot,
                row.guild_id,
                row.user_id,
                row.total_xp,
                row.messages,
                level,
                xp
            )
            .execute(&mut *conn)
            .await?;
            rows += result.rows_affected();
        }
        Ok(rows)
    }
}
