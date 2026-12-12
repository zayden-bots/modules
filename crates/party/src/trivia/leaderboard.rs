use jiff::Timestamp;
use sqlx::PgPool;

use crate::error::Result;

pub const PAGE_SIZE: i64 = 10;
pub const MAX_PAGE: u32 = 1000;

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
    application_id: i64,
    since: Option<Timestamp>,
    until: Option<Timestamp>,
    limit: i64,
    offset: i64,
) -> Result<Vec<(i64, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT user_id, count(*) AS "points!"
        FROM party_trivia_answers
        WHERE guild_id = $1 AND application_id = $2 AND verdict = 'correct'
            AND ($3::text::timestamptz IS NULL OR graded_at >= $3::text::timestamptz)
            AND ($4::text::timestamptz IS NULL OR graded_at < $4::text::timestamptz)
        GROUP BY user_id
        ORDER BY count(*) DESC, max(graded_at), user_id
        LIMIT $5 OFFSET $6"#,
        guild_id,
        application_id,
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
    application_id: i64,
    since: Option<Timestamp>,
    until: Option<Timestamp>,
    page: u32,
) -> Result<Page> {
    let offset = i64::from(page.min(MAX_PAGE)) * PAGE_SIZE;
    let mut rows =
        ranking(pool, guild_id, application_id, since, until, PAGE_SIZE + 1, offset)
            .await?;

    let has_next = i64::try_from(rows.len()).is_ok_and(|len| len > PAGE_SIZE);
    rows.truncate(usize::try_from(PAGE_SIZE).unwrap_or(usize::MAX));

    let entries = rows
        .into_iter()
        .zip(offset + 1..)
        .map(|((user_id, points), rank)| Entry { rank, user_id, points })
        .collect();
    Ok(Page { entries, has_next })
}

pub async fn top(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    since: Timestamp,
    until: Timestamp,
) -> Result<Option<i64>> {
    let rows =
        ranking(pool, guild_id, application_id, Some(since), Some(until), 1, 0)
            .await?;
    Ok(rows.first().map(|(user_id, _)| *user_id))
}

pub async fn points(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    user_id: i64,
) -> Result<i64> {
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
        FROM party_trivia_answers
        WHERE guild_id = $1 AND application_id = $2 AND user_id = $3
            AND verdict = 'correct'"#,
        guild_id,
        application_id,
        user_id
    )
    .fetch_one(pool)
    .await?;
    Ok(count)
}
