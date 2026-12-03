use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use sqlx::PgPool;

use crate::error::Result;
use crate::kind::PromptKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartySettings {
    pub guild_id: i64,
    pub application_id: i64,
    pub disabled_kinds: Vec<PromptKind>,
    pub qotd_channel_id: Option<i64>,
    pub qotd_hour_utc: Option<i16>,
    pub qotd_last_posted: Option<jiff::civil::Date>,
}

impl PartySettings {
    #[must_use]
    pub const fn empty(guild_id: i64, application_id: i64) -> Self {
        Self {
            guild_id,
            application_id,
            disabled_kinds: Vec::new(),
            qotd_channel_id: None,
            qotd_hour_utc: None,
            qotd_last_posted: None,
        }
    }

    #[must_use]
    pub fn is_enabled(&self, kind: PromptKind) -> bool {
        !self.disabled_kinds.contains(&kind)
    }
}

pub async fn get(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
) -> Result<PartySettings> {
    let row = sqlx::query!(
        r#"SELECT
            disabled_kinds,
            qotd_channel_id,
            qotd_hour_utc,
            qotd_last_posted AS "qotd_last_posted: jiff_sqlx::Date"
        FROM party_settings
        WHERE guild_id = $1 AND application_id = $2"#,
        guild_id,
        application_id
    )
    .fetch_optional(pool)
    .await?;

    let Some(row) = row else {
        return Ok(PartySettings::empty(guild_id, application_id));
    };

    let disabled_kinds = row
        .disabled_kinds
        .iter()
        .filter_map(|value| match value.parse() {
            Ok(kind) => Some(kind),
            Err(error) => {
                tracing::warn!(%error, "skipping unknown disabled party kind");
                None
            },
        })
        .collect();

    Ok(PartySettings {
        guild_id,
        application_id,
        disabled_kinds,
        qotd_channel_id: row.qotd_channel_id,
        qotd_hour_utc: row.qotd_hour_utc,
        qotd_last_posted: row.qotd_last_posted.map(jiff_sqlx::Date::to_jiff),
    })
}

pub async fn upsert(pool: &PgPool, settings: &PartySettings) -> Result<()> {
    let disabled: Vec<String> = settings
        .disabled_kinds
        .iter()
        .map(|kind| kind.as_str().to_owned())
        .collect();

    let mut tx = pool.begin().await?;

    sqlx::query!(
        "INSERT INTO guilds (id) VALUES ($1) ON CONFLICT DO NOTHING",
        settings.guild_id
    )
    .execute(&mut *tx)
    .await?;

    let last_posted = settings.qotd_last_posted.map(|date| date.to_string());
    sqlx::query!(
        "INSERT INTO party_settings
            (guild_id, application_id, disabled_kinds, qotd_channel_id, qotd_hour_utc, qotd_last_posted)
        VALUES ($1, $2, $3, $4, $5, $6::text::date)
        ON CONFLICT (guild_id, application_id) DO UPDATE SET
            disabled_kinds = EXCLUDED.disabled_kinds,
            qotd_channel_id = EXCLUDED.qotd_channel_id,
            qotd_hour_utc = EXCLUDED.qotd_hour_utc,
            qotd_last_posted = EXCLUDED.qotd_last_posted",
        settings.guild_id,
        settings.application_id,
        &disabled,
        settings.qotd_channel_id,
        settings.qotd_hour_utc,
        last_posted
    )
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

pub struct SettingsCache {
    cache: Cache<(i64, i64), Arc<PartySettings>>,
}

impl SettingsCache {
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
        application_id: i64,
    ) -> Result<Arc<PartySettings>> {
        let key = (guild_id, application_id);
        if let Some(settings) = self.cache.get(&key).await {
            return Ok(settings);
        }

        let settings = Arc::new(get(pool, guild_id, application_id).await?);
        self.cache.insert(key, Arc::clone(&settings)).await;
        Ok(settings)
    }

    pub async fn put(&self, pool: &PgPool, settings: PartySettings) -> Result<()> {
        upsert(pool, &settings).await?;
        self.invalidate(settings.guild_id, settings.application_id).await;
        Ok(())
    }

    pub async fn invalidate(&self, guild_id: i64, application_id: i64) {
        self.cache.invalidate(&(guild_id, application_id)).await;
    }
}

impl Default for SettingsCache {
    fn default() -> Self {
        Self::new()
    }
}
