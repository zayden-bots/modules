use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_core::paginate::{self, PAGE_SIZE, Window};

use crate::error::Result;
use crate::game::Game;

pub const MAX_PAGE: u32 = contracts::board::MAX_PAGE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScoreRow {
    pub user_id: i64,
    pub score: i64,
    pub best: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub rows: Vec<ScoreRow>,
    pub has_next: bool,
}

pub async fn award(
    pool: &PgPool,
    slot: Slot,
    guild_id: i64,
    user_id: i64,
    game: Game,
    points: i32,
) -> Result<()> {
    let points = points.max(1);
    ensure_guild(pool, guild_id).await?;
    sqlx::query!(
        "INSERT INTO arcade_scores (slot, guild_id, user_id, game, score, best)
        VALUES ($6, $1, $2, $3, $4, $5)
        ON CONFLICT (slot, guild_id, game, user_id) DO UPDATE SET
            score = arcade_scores.score + EXCLUDED.score,
            best = GREATEST(arcade_scores.best, EXCLUDED.best)",
        guild_id,
        user_id,
        game.as_str(),
        i64::from(points),
        points,
        slot.as_str()
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn page(
    pool: &PgPool,
    slot: Slot,
    game: Game,
    guild_id: Option<i64>,
    page: u32,
) -> Result<Page> {
    let page = page.clamp(1, MAX_PAGE);
    let window = Window::new(page, PAGE_SIZE);
    let rows: Vec<ScoreRow> = sqlx::query!(
        r#"SELECT user_id, SUM(score)::bigint AS "score!", MAX(best) AS "best!"
        FROM arcade_scores
        WHERE slot = $5 AND game = $1 AND ($2::bigint IS NULL OR guild_id = $2)
        GROUP BY user_id
        ORDER BY 2 DESC, 3 DESC, user_id
        LIMIT $3 OFFSET $4"#,
        game.as_str(),
        guild_id,
        window.fetch_limit(),
        window.offset(),
        slot.as_str()
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| ScoreRow { user_id: row.user_id, score: row.score, best: row.best })
    .collect();

    let (rows, has_next) = window.split(rows);
    Ok(Page { rows, has_next })
}

pub async fn rank(
    pool: &PgPool,
    slot: Slot,
    game: Game,
    guild_id: Option<i64>,
    user_id: i64,
) -> Result<Option<i64>> {
    let position = sqlx::query_scalar!(
        r#"SELECT position AS "position!" FROM (
            SELECT user_id, ROW_NUMBER() OVER (ORDER BY SUM(score) DESC, MAX(best) DESC, user_id) AS position
            FROM arcade_scores
            WHERE slot = $4 AND game = $1 AND ($2::bigint IS NULL OR guild_id = $2)
            GROUP BY user_id
        ) ranked WHERE user_id = $3"#,
        game.as_str(),
        guild_id,
        user_id,
        slot.as_str()
    )
    .fetch_optional(pool)
    .await?;
    Ok(position)
}

#[must_use]
pub fn page_of_rank(rank: i64) -> u32 {
    paginate::page_of_rank(rank.max(1).unsigned_abs(), PAGE_SIZE).clamp(1, MAX_PAGE)
}
