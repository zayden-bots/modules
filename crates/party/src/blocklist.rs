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
