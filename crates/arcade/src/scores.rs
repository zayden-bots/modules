use sqlx::PgPool;

use crate::error::Result;
use crate::game::Game;

pub const PAGE_SIZE: i64 = 10;
pub const MAX_PAGE: u32 = 10_000;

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

pub(crate) async fn ensure_guild(pool: &PgPool, guild_id: i64) -> Result<()> {
    sqlx::query!(
        "INSERT INTO guilds (id) VALUES ($1) ON CONFLICT DO NOTHING",
        guild_id
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn award(
    pool: &PgPool,
    guild_id: i64,
    user_id: i64,
    game: Game,
    points: i32,
) -> Result<()> {
    let points = points.max(1);
    ensure_guild(pool, guild_id).await?;
    sqlx::query!(
        "INSERT INTO arcade_scores (guild_id, user_id, game, score, best)
        VALUES ($1, $2, $3, $4, $5)
        ON CONFLICT (guild_id, game, user_id) DO UPDATE SET
            score = arcade_scores.score + EXCLUDED.score,
            best = GREATEST(arcade_scores.best, EXCLUDED.best)",
        guild_id,
        user_id,
        game.as_str(),
        i64::from(points),
        points
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn page(
    pool: &PgPool,
    game: Game,
    guild_id: Option<i64>,
    page: u32,
) -> Result<Page> {
    let page = page.clamp(1, MAX_PAGE);
    let offset = i64::from(page - 1) * PAGE_SIZE;
    let mut rows: Vec<ScoreRow> = sqlx::query!(
        r#"SELECT user_id, SUM(score)::bigint AS "score!", MAX(best) AS "best!"
        FROM arcade_scores
        WHERE game = $1 AND ($2::bigint IS NULL OR guild_id = $2)
        GROUP BY user_id
        ORDER BY 2 DESC, 3 DESC, user_id
        LIMIT $3 OFFSET $4"#,
        game.as_str(),
        guild_id,
        PAGE_SIZE + 1,
        offset
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| ScoreRow { user_id: row.user_id, score: row.score, best: row.best })
    .collect();

    let has_next = i64::try_from(rows.len()).is_ok_and(|len| len > PAGE_SIZE);
    rows.truncate(usize::try_from(PAGE_SIZE).unwrap_or(usize::MAX));
    Ok(Page { rows, has_next })
}

pub async fn rank(
    pool: &PgPool,
    game: Game,
    guild_id: Option<i64>,
    user_id: i64,
) -> Result<Option<i64>> {
    let position = sqlx::query_scalar!(
        r#"SELECT position AS "position!" FROM (
            SELECT user_id, ROW_NUMBER() OVER (ORDER BY SUM(score) DESC, MAX(best) DESC, user_id) AS position
            FROM arcade_scores
            WHERE game = $1 AND ($2::bigint IS NULL OR guild_id = $2)
            GROUP BY user_id
        ) ranked WHERE user_id = $3"#,
        game.as_str(),
        guild_id,
        user_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(position)
}

#[must_use]
pub fn page_of_rank(rank: i64) -> u32 {
    let page = (rank.max(1) - 1) / PAGE_SIZE + 1;
    u32::try_from(page).unwrap_or(MAX_PAGE).clamp(1, MAX_PAGE)
}
