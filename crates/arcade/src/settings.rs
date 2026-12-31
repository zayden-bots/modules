use std::sync::Arc;

use sqlx::{PgExecutor, PgPool};
use zayden_app::config::{Area, Field, GuildSettings, Shown, changes};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;

use crate::error::{ArcadeError, Result};

const AREA: Area = Area::new("Arcade");

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArcadeConfig {
    pub pie_channel_ids: Vec<i64>,
    pub pie_rate: i16,
}

impl ArcadeConfig {
    #[must_use]
    pub fn shown(&self) -> Vec<Field> {
        vec![
            ("Pie channels", Shown::channels(&self.pie_channel_ids)),
            ("Pie chance", Shown::plain(format_args!("{}%", self.pie_rate))),
        ]
    }
}

pub async fn load(
    executor: impl PgExecutor<'_>,
    guild_id: i64,
) -> Result<ArcadeConfig> {
    let row = sqlx::query!(
        r#"SELECT
            (SELECT pie_channel_ids FROM arcade_settings WHERE guild_id = $1) AS "pie_channel_ids?",
            (SELECT pie_rate FROM arcade_settings WHERE guild_id = $1) AS "pie_rate?""#,
        guild_id
    )
    .fetch_one(executor)
    .await?;
    Ok(ArcadeConfig {
        pie_channel_ids: row.pie_channel_ids.unwrap_or_default(),
        pie_rate: row.pie_rate.unwrap_or(0),
    })
}

pub async fn add_pie_channel(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    by: Editor,
) -> Result<Vec<i64>> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild_id).await?;
    let old = load(&mut *tx, guild_id).await?;
    ensure_guild(&mut *tx, guild_id).await?;
    let ids = sqlx::query_scalar!(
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
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ArcadeError::TooManyPieChannels)?;
    let new = load(&mut *tx, guild_id).await?;
    AREA.log(&mut tx, guild_id, by, &changes(&old.shown(), &new.shown())).await?;
    tx.commit().await?;
    Ok(ids)
}

pub async fn remove_pie_channel(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    by: Editor,
) -> Result<Vec<i64>> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild_id).await?;
    let old = load(&mut *tx, guild_id).await?;
    let ids = sqlx::query_scalar!(
        "UPDATE arcade_settings SET pie_channel_ids = array_remove(pie_channel_ids, $2)
        WHERE guild_id = $1 RETURNING pie_channel_ids",
        guild_id,
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    let new = load(&mut *tx, guild_id).await?;
    AREA.log(&mut tx, guild_id, by, &changes(&old.shown(), &new.shown())).await?;
    tx.commit().await?;
    Ok(ids.unwrap_or_default())
}

pub async fn set_pie_rate(
    pool: &PgPool,
    guild_id: i64,
    rate: i64,
    by: Editor,
) -> Result<()> {
    let rate = i16::try_from(rate)
        .ok()
        .filter(|rate| (0..=100).contains(rate))
        .ok_or(ArcadeError::InvalidRate)?;
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild_id).await?;
    let old = load(&mut *tx, guild_id).await?;
    ensure_guild(&mut *tx, guild_id).await?;
    sqlx::query!(
        "INSERT INTO arcade_settings (guild_id, pie_rate) VALUES ($1, $2)
        ON CONFLICT (guild_id) DO UPDATE SET pie_rate = EXCLUDED.pie_rate",
        guild_id,
        rate
    )
    .execute(&mut *tx)
    .await?;
    let new = load(&mut *tx, guild_id).await?;
    AREA.log(&mut tx, guild_id, by, &changes(&old.shown(), &new.shown())).await?;
    tx.commit().await?;
    Ok(())
}

pub struct ConfigCache {
    cache: GuildSettings<i64, Arc<ArcadeConfig>>,
}

impl ConfigCache {
    #[must_use]
    pub fn new() -> Self {
        Self { cache: GuildSettings::new(10_000) }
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
