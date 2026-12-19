use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::parents::{ensure_guild, ensure_user};
use zayden_core::as_i64;

pub const POINTS_CORRECT: i32 = 10;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ScoreRow {
    pub user_id: i64,
    pub points: i32,
    pub correct: i32,
    pub played: i32,
}

impl ScoreRow {
    #[must_use]
    pub const fn user(&self) -> UserId {
        UserId::new(self.user_id.cast_unsigned())
    }

    pub async fn record(
        pool: &PgPool,
        slot: Slot,
        guild_id: GuildId,
        user_id: UserId,
        username: &str,
        game: &str,
        correct: bool,
    ) -> sqlx::Result<()> {
        let guild = as_i64(guild_id.get());
        let discord_id = as_i64(user_id.get());

        ensure_guild(pool, guild).await?;

        ensure_user(pool, discord_id, username).await?;

        let points = if correct { POINTS_CORRECT } else { 0 };
        let hit = i32::from(correct);

        sqlx::query!(
            r#"
            INSERT INTO jellyfin_game_scores
                (slot, guild_id, user_id, game, points, correct, played, last_played_at)
            VALUES ($6, $1, $2, $3, $4, $5, 1, now())
            ON CONFLICT (slot, guild_id, user_id, game) DO UPDATE SET
                points = jellyfin_game_scores.points + EXCLUDED.points,
                correct = jellyfin_game_scores.correct + EXCLUDED.correct,
                played = jellyfin_game_scores.played + 1,
                last_played_at = now()
            "#,
            guild,
            discord_id,
            game,
            points,
            hit,
            slot.as_str(),
        )
        .execute(pool)
        .await?;

        Ok(())
    }

    pub async fn leaderboard(
        pool: &PgPool,
        slot: Slot,
        guild_id: GuildId,
        game: Option<&str>,
        limit: i64,
    ) -> sqlx::Result<Vec<Self>> {
        sqlx::query_as!(
            Self,
            r#"
            SELECT user_id,
                   SUM(points)::int AS "points!",
                   SUM(correct)::int AS "correct!",
                   SUM(played)::int AS "played!"
            FROM jellyfin_game_scores
            WHERE slot = $4 AND guild_id = $1 AND ($2::text IS NULL OR game = $2)
            GROUP BY user_id
            ORDER BY "points!" DESC
            LIMIT $3
            "#,
            as_i64(guild_id.get()),
            game,
            limit,
            slot.as_str()
        )
        .fetch_all(pool)
        .await
    }
}
