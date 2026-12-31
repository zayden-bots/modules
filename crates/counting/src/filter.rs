use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use sqlx::PgPool;
use zayden_app::config::{Shown, added, removed};
use zayden_app::mod_log::Editor;

use crate::error::{CountingError, Result};
use crate::pattern::Pattern;
use crate::settings::area;

pub const MAX_FILTERS: i64 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub id: i64,
    pub pattern: Pattern,
}

pub async fn list(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<Vec<Filter>> {
    let rows = sqlx::query!(
        "SELECT f.id, f.pattern FROM counting_filters f
        JOIN counting_channels c ON c.channel_id = f.channel_id
        WHERE f.channel_id = $1 AND c.guild_id = $2
        ORDER BY f.id",
        channel_id,
        guild_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| match Pattern::new(&row.pattern) {
            Ok(pattern) => Some(Filter { id: row.id, pattern }),
            Err(e) => {
                tracing::debug!(filter = row.id, error = %e, "skipping stored filter");
                None
            },
        })
        .collect())
}

pub async fn add(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    source: &str,
    by: Editor,
) -> Result<Filter> {
    let pattern = Pattern::new(source).map_err(CountingError::InvalidFilter)?;
    let mut tx = pool.begin().await?;
    area(channel_id).lock(&mut tx, guild_id).await?;
    sqlx::query_scalar!(
        "SELECT channel_id FROM counting_channels
        WHERE channel_id = $1 AND guild_id = $2 AND enabled FOR UPDATE",
        channel_id,
        guild_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS(
            SELECT 1 FROM counting_filters WHERE channel_id = $1 AND pattern = $2
        ) AS "exists!""#,
        channel_id,
        pattern.as_str()
    )
    .fetch_one(&mut *tx)
    .await?;
    if exists {
        return Err(CountingError::FilterExists);
    }
    let count = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "count!" FROM counting_filters WHERE channel_id = $1"#,
        channel_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if count >= MAX_FILTERS {
        return Err(CountingError::FilterLimit);
    }
    let id = sqlx::query_scalar!(
        "INSERT INTO counting_filters (channel_id, pattern) VALUES ($1, $2)
        ON CONFLICT (channel_id, pattern) DO NOTHING RETURNING id",
        channel_id,
        pattern.as_str()
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::FilterExists)?;
    let line = added(format_args!("filter {}", Shown::code(pattern.as_str())));
    area(channel_id).log(&mut tx, guild_id, by, &[line]).await?;
    tx.commit().await?;
    Ok(Filter { id, pattern })
}

pub async fn remove(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    id: i64,
    by: Editor,
) -> Result<bool> {
    let mut tx = pool.begin().await?;
    area(channel_id).lock(&mut tx, guild_id).await?;
    let pattern = sqlx::query_scalar!(
        "DELETE FROM counting_filters f USING counting_channels c
        WHERE f.id = $1 AND f.channel_id = $2
            AND c.channel_id = f.channel_id AND c.guild_id = $3
        RETURNING f.pattern",
        id,
        channel_id,
        guild_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(pattern) = &pattern {
        let line = removed(format_args!("filter {}", Shown::code(pattern)));
        area(channel_id).log(&mut tx, guild_id, by, &[line]).await?;
    }
    tx.commit().await?;
    Ok(pattern.is_some())
}

async fn load(pool: &PgPool, channel_id: i64) -> Result<Arc<[Pattern]>> {
    let rows = sqlx::query_scalar!(
        "SELECT pattern FROM counting_filters WHERE channel_id = $1 ORDER BY id",
        channel_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().filter_map(|source| Pattern::new(source).ok()).collect())
}

pub struct FilterCache {
    cache: Cache<i64, Arc<[Pattern]>>,
}

impl FilterCache {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: Cache::builder()
                .max_capacity(50_000)
                .time_to_live(Duration::from_secs(60))
                .build(),
        }
    }

    pub async fn get(
        &self,
        pool: &PgPool,
        channel_id: i64,
    ) -> Result<Arc<[Pattern]>> {
        if let Some(cached) = self.cache.get(&channel_id).await {
            return Ok(cached);
        }
        let patterns = load(pool, channel_id).await?;
        self.cache.insert(channel_id, Arc::clone(&patterns)).await;
        Ok(patterns)
    }

    pub async fn invalidate(&self, channel_id: i64) {
        self.cache.invalidate(&channel_id).await;
    }
}

impl Default for FilterCache {
    fn default() -> Self {
        Self::new()
    }
}
