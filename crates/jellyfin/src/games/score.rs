use contracts::board::MAX_PAGE;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::parents::{ensure_guild, ensure_user};
use zayden_core::as_i64;
use zayden_core::paginate::{PAGE_SIZE, Window};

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

    /// All games together when `game` is `None`; the flag is whether more follow.
    pub async fn page(
        pool: &PgPool,
        slot: Slot,
        guild_id: GuildId,
        game: Option<&str>,
        page: u32,
    ) -> sqlx::Result<(Vec<Self>, bool)> {
        let window = Window::new(page.min(MAX_PAGE), PAGE_SIZE);
        let rows = sqlx::query_as!(
            Self,
            r#"
            SELECT user_id,
                   SUM(points)::int AS "points!",
                   SUM(correct)::int AS "correct!",
                   SUM(played)::int AS "played!"
            FROM jellyfin_game_scores
            WHERE slot = $5 AND guild_id = $1 AND ($2::text IS NULL OR game = $2)
            GROUP BY user_id
            HAVING SUM(points) > 0
            ORDER BY SUM(points) DESC, user_id
            LIMIT $3 OFFSET $4
            "#,
            as_i64(guild_id.get()),
            game,
            window.fetch_limit(),
            window.offset(),
            slot.as_str()
        )
        .fetch_all(pool)
        .await?;
        Ok(window.split(rows))
    }

    /// 1-based position in the order of `page`.
    pub async fn rank(
        pool: &PgPool,
        slot: Slot,
        guild_id: GuildId,
        game: Option<&str>,
        user_id: UserId,
    ) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar!(
            r#"
            SELECT position AS "position!" FROM (
                SELECT user_id,
                       ROW_NUMBER() OVER (ORDER BY SUM(points) DESC, user_id) AS position
                FROM jellyfin_game_scores
                WHERE slot = $4 AND guild_id = $1 AND ($2::text IS NULL OR game = $2)
                GROUP BY user_id
                HAVING SUM(points) > 0
            ) ranked WHERE user_id = $3
            "#,
            as_i64(guild_id.get()),
            game,
            as_i64(user_id.get()),
            slot.as_str()
        )
        .fetch_optional(pool)
        .await
    }
}
