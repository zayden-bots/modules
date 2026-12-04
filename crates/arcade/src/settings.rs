use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use sqlx::PgPool;

use crate::error::{ArcadeError, Result};
use crate::scores;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArcadeConfig {
    pub pie_channel_ids: Vec<i64>,
    pub pie_rate: i16,
    pub counting_channel_id: Option<i64>,
}

pub async fn load(pool: &PgPool, guild_id: i64) -> Result<ArcadeConfig> {
    let row = sqlx::query!(
        r#"SELECT
            (SELECT pie_channel_ids FROM arcade_settings WHERE guild_id = $1) AS "pie_channel_ids?",
            (SELECT pie_rate FROM arcade_settings WHERE guild_id = $1) AS "pie_rate?",
            (SELECT channel_id FROM arcade_counting WHERE guild_id = $1) AS "counting_channel_id?""#,
        guild_id
    )
    .fetch_one(pool)
    .await?;
    Ok(ArcadeConfig {
        pie_channel_ids: row.pie_channel_ids.unwrap_or_default(),
        pie_rate: row.pie_rate.unwrap_or(0),
        counting_channel_id: row.counting_channel_id,
    })
}

pub async fn add_pie_channel(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<Vec<i64>> {
    scores::ensure_guild(pool, guild_id).await?;
    sqlx::query_scalar!(
        "INSERT INTO arcade_settings (guild_id, pie_channel_ids) VALUES ($1, ARRAY[$2::bigint])
        ON CONFLICT (guild_id) DO UPDATE SET pie_channel_ids =
            CASE WHEN $2 = ANY (arcade_settings.pie_channel_ids) THEN arcade_settings.pie_channel_ids
                 ELSE arcade_settings.pie_channel_ids || $2::bigint END
        WHERE $2 = ANY (arcade_settings.pie_channel_ids)
           OR cardinality(arcade_settings.pie_channel_ids) < 10
        RETURNING pie_channel_ids",
        guild_id,
        channel_id
    )
    .fetch_optional(pool)
    .await?
    .ok_or(ArcadeError::TooManyPieChannels)
}

pub async fn remove_pie_channel(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<Vec<i64>> {
    let ids = sqlx::query_scalar!(
        "UPDATE arcade_settings SET pie_channel_ids = array_remove(pie_channel_ids, $2)
        WHERE guild_id = $1 RETURNING pie_channel_ids",
        guild_id,
        channel_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(ids.unwrap_or_default())
}

pub async fn set_pie_rate(pool: &PgPool, guild_id: i64, rate: i64) -> Result<()> {
    let rate = i16::try_from(rate)
        .ok()
        .filter(|rate| (0..=100).contains(rate))
        .ok_or(ArcadeError::InvalidRate)?;
    scores::ensure_guild(pool, guild_id).await?;
    sqlx::query!(
        "INSERT INTO arcade_settings (guild_id, pie_rate) VALUES ($1, $2)
        ON CONFLICT (guild_id) DO UPDATE SET pie_rate = EXCLUDED.pie_rate",
        guild_id,
        rate
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub struct ConfigCache {
    cache: Cache<i64, Arc<ArcadeConfig>>,
}

impl ConfigCache {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: Cache::builder()
                .max_capacity(10_000)
                .time_to_live(Duration::from_secs(60))
                .build(),
        }
    }

    pub async fn get(
        &self,
        pool: &PgPool,
        guild_id: i64,
    ) -> Result<Arc<ArcadeConfig>> {
        if let Some(config) = self.cache.get(&guild_id).await {
            return Ok(config);
        }

        let config = Arc::new(load(pool, guild_id).await?);
        self.cache.insert(guild_id, Arc::clone(&config)).await;
        Ok(config)
    }

    pub async fn invalidate(&self, guild_id: i64) {
        self.cache.invalidate(&guild_id).await;
    }
}

impl Default for ConfigCache {
    fn default() -> Self {
        Self::new()
    }
}
