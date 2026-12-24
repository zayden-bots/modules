use async_trait::async_trait;
use contracts::{ContractError, LevelReader};
use serenity::all::{GuildId, UserId};
use sqlx::PgConnection;
use zayden_app::applications::Slot;
use zayden_core::as_i64;

/// Members' levels, for modules that depend on them.
pub struct LevelsReader;

#[async_trait]
impl LevelReader for LevelsReader {
    async fn global_level(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
    ) -> Result<i32, ContractError> {
        let level = sqlx::query_scalar!(
            r#"SELECT level AS "level!" FROM global_levels WHERE slot = $1 AND user_id = $2"#,
            slot.as_str(),
            as_i64(user.get())
        )
        .fetch_optional(conn)
        .await?;
        Ok(level.unwrap_or(0))
    }

    async fn guild_level(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        guild: GuildId,
        user: UserId,
    ) -> Result<i32, ContractError> {
        let level = sqlx::query_scalar!(
            "SELECT level FROM guild_levels
            WHERE slot = $1 AND guild_id = $2 AND user_id = $3",
            slot.as_str(),
            as_i64(guild.get()),
            as_i64(user.get())
        )
        .fetch_optional(conn)
        .await?;
        Ok(level.unwrap_or(0))
    }
}
