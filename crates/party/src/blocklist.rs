use sqlx::PgPool;

use crate::error::Result;
use crate::rating::Rating;

#[derive(Debug, Clone, Copy)]
pub struct GifReport<'a> {
    pub url: &'a str,
    pub rating: Rating,
    pub reason: Option<&'a str>,
    pub reported_by: Option<i64>,
    pub guild_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingReport {
    pub url: String,
    pub rating: Rating,
    pub reason: Option<String>,
    pub reported_by: Option<i64>,
    pub guild_id: Option<i64>,
    pub at: jiff::Timestamp,
}

pub async fn list_pending(
    pool: &PgPool,
    limit: i64,
    offset: i64,
) -> Result<Vec<PendingReport>> {
    let rows = sqlx::query!(
        r#"SELECT url, rating, reason, reported_by, guild_id,
            at AS "at: jiff_sqlx::Timestamp"
        FROM party_gif_blocklist
        WHERE NOT reviewed
        ORDER BY at, url
        LIMIT $1 OFFSET $2"#,
        limit,
        offset
    )
    .fetch_all(pool)
    .await?;

    rows.into_iter()
        .map(|r| {
            Ok(PendingReport {
                url: r.url,
                rating: r.rating.parse()?,
                reason: r.reason,
                reported_by: r.reported_by,
                guild_id: r.guild_id,
                at: r.at.to_jiff(),
            })
        })
        .collect()
}

pub async fn pending_count(pool: &PgPool) -> Result<i64> {
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM party_gif_blocklist WHERE NOT reviewed"#
    )
    .fetch_one(pool)
    .await?;
    Ok(count)
}

pub async fn confirm(pool: &PgPool, url: &str) -> Result<bool> {
    let result = sqlx::query!(
        "UPDATE party_gif_blocklist SET reviewed = TRUE WHERE url = $1 AND NOT reviewed",
        url
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn unblock(pool: &PgPool, url: &str) -> Result<bool> {
    let result = sqlx::query!("DELETE FROM party_gif_blocklist WHERE url = $1", url)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn is_blocked(pool: &PgPool, url: &str) -> Result<bool> {
    let blocked = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM party_gif_blocklist WHERE url = $1) AS "blocked!""#,
        url
    )
    .fetch_one(pool)
    .await?;
    Ok(blocked)
}

pub async fn report(pool: &PgPool, report: GifReport<'_>) -> Result<bool> {
    let result = sqlx::query!(
        "INSERT INTO party_gif_blocklist (url, rating, reason, reported_by, guild_id) \
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (url) DO NOTHING",
        report.url,
        report.rating.as_str(),
        report.reason,
        report.reported_by,
        report.guild_id
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}
