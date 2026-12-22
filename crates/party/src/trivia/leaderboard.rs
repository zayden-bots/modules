use jiff::Timestamp;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::paginate;

use crate::error::Result;

pub const PAGE_SIZE: i64 = paginate::PAGE_SIZE as i64;
pub const MAX_PAGE: u32 = contracts::board::MAX_PAGE;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub rank: i64,
    pub user_id: i64,
    pub points: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub entries: Vec<Entry>,
    pub has_next: bool,
}

async fn ranking(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    since: Option<Timestamp>,
    until: Option<Timestamp>,
    limit: i64,
    offset: i64,
) -> Result<Vec<(i64, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT a.user_id, count(*) AS "points!"
        FROM party_trivia_answers a
        JOIN party_trivia_rounds r ON r.id = a.round_id
        WHERE a.guild_id = $1 AND a.slot = $2 AND a.verdict = 'correct'
            AND r.revealed_at IS NOT NULL
            AND ($3::text::timestamptz IS NULL OR a.graded_at >= $3::text::timestamptz)
            AND ($4::text::timestamptz IS NULL OR a.graded_at < $4::text::timestamptz)
        GROUP BY a.user_id
        ORDER BY count(*) DESC, max(a.graded_at), a.user_id
        LIMIT $5 OFFSET $6"#,
        guild_id,
        slot.as_str(),
        since.map(|ts| ts.to_string()),
        until.map(|ts| ts.to_string()),
        limit,
        offset
    )
    .fetch_all(pool)
    .await?;

    Ok(rows.into_iter().map(|row| (row.user_id, row.points)).collect())
}

pub async fn page(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    since: Option<Timestamp>,
    until: Option<Timestamp>,
    page: u32,
) -> Result<Page> {
    let offset = i64::from(page.min(MAX_PAGE)) * PAGE_SIZE;
    let mut rows =
        ranking(pool, guild_id, slot, since, until, PAGE_SIZE + 1, offset).await?;

    let has_next = i64::try_from(rows.len()).is_ok_and(|len| len > PAGE_SIZE);
    rows.truncate(usize::try_from(PAGE_SIZE).unwrap_or(usize::MAX));

    let entries = rows
        .into_iter()
        .zip(offset + 1..)
        .map(|((user_id, points), rank)| Entry { rank, user_id, points })
        .collect();
    Ok(Page { entries, has_next })
}

/// 1-based position in the order of `page`.
pub async fn rank(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    since: Option<Timestamp>,
    user_id: i64,
) -> Result<Option<i64>> {
    let position = sqlx::query_scalar!(
        r#"SELECT position AS "position!" FROM (
            SELECT a.user_id,
                ROW_NUMBER() OVER (ORDER BY count(*) DESC, max(a.graded_at), a.user_id) AS position
            FROM party_trivia_answers a
            JOIN party_trivia_rounds r ON r.id = a.round_id
            WHERE a.guild_id = $1 AND a.slot = $2 AND a.verdict = 'correct'
                AND r.revealed_at IS NOT NULL
                AND ($3::text::timestamptz IS NULL OR a.graded_at >= $3::text::timestamptz)
            GROUP BY a.user_id
        ) ranked WHERE user_id = $4"#,
        guild_id,
        slot.as_str(),
        since.map(|ts| ts.to_string()),
        user_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(position)
}

pub async fn top(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    since: Timestamp,
    until: Timestamp,
) -> Result<Option<i64>> {
    let rows = ranking(pool, guild_id, slot, Some(since), Some(until), 1, 0).await?;
    Ok(rows.first().map(|(user_id, _)| *user_id))
}

pub async fn points(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    user_id: i64,
) -> Result<i64> {
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
        FROM party_trivia_answers a
        JOIN party_trivia_rounds r ON r.id = a.round_id
        WHERE a.guild_id = $1 AND a.slot = $2 AND a.user_id = $3
            AND a.verdict = 'correct' AND r.revealed_at IS NOT NULL"#,
        guild_id,
        slot.as_str(),
        user_id
    )
    .fetch_one(pool)
    .await?;
    Ok(count)
}
