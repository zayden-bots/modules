use std::sync::Arc;
use std::time::Duration;

use jiff::civil::Date;
use moka::future::Cache;
use sqlx::{PgPool, Postgres, Transaction};

use crate::error::{PartyError, Result};
use crate::kind::PromptKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartySettings {
    pub guild_id: i64,
    pub application_id: i64,
    pub disabled_kinds: Vec<PromptKind>,
    pub qotd_channel_id: Option<i64>,
    pub qotd_hour_utc: Option<i16>,
    pub qotd_last_posted: Option<Date>,
    pub trivia: TriviaSettings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriviaSettings {
    pub reveal_secs: i32,
    pub review_channel_id: Option<i64>,
    pub review_correct: bool,
    pub weekly_role_id: Option<i64>,
    pub monthly_role_id: Option<i64>,
}

impl TriviaSettings {
    pub const DEFAULT_REVEAL_SECS: i32 = 30;
}

impl Default for TriviaSettings {
    fn default() -> Self {
        Self {
            reveal_secs: Self::DEFAULT_REVEAL_SECS,
            review_channel_id: None,
            review_correct: false,
            weekly_role_id: None,
            monthly_role_id: None,
        }
    }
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
            trivia: TriviaSettings {
                reveal_secs: TriviaSettings::DEFAULT_REVEAL_SECS,
                review_channel_id: None,
                review_correct: false,
                weekly_role_id: None,
                monthly_role_id: None,
            },
        }
    }

    #[must_use]
    pub fn is_enabled(&self, kind: PromptKind) -> bool {
        !self.disabled_kinds.contains(&kind)
    }
}

struct SettingsRow {
    guild_id: i64,
    application_id: i64,
    disabled_kinds: Vec<String>,
    qotd_channel_id: Option<i64>,
    qotd_hour_utc: Option<i16>,
    qotd_last_posted: Option<jiff_sqlx::Date>,
    trivia_reveal_secs: i32,
    trivia_review_channel_id: Option<i64>,
    trivia_review_correct: bool,
    trivia_weekly_role_id: Option<i64>,
    trivia_monthly_role_id: Option<i64>,
}

impl From<SettingsRow> for PartySettings {
    fn from(row: SettingsRow) -> Self {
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

        Self {
            guild_id: row.guild_id,
            application_id: row.application_id,
            disabled_kinds,
            qotd_channel_id: row.qotd_channel_id,
            qotd_hour_utc: row.qotd_hour_utc,
            qotd_last_posted: row.qotd_last_posted.map(jiff_sqlx::Date::to_jiff),
            trivia: TriviaSettings {
                reveal_secs: row.trivia_reveal_secs,
                review_channel_id: row.trivia_review_channel_id,
                review_correct: row.trivia_review_correct,
                weekly_role_id: row.trivia_weekly_role_id,
                monthly_role_id: row.trivia_monthly_role_id,
            },
        }
    }
}

pub async fn get(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
) -> Result<PartySettings> {
    let row = sqlx::query_as!(
        SettingsRow,
        r#"SELECT
            guild_id,
            application_id,
            disabled_kinds,
            qotd_channel_id,
            qotd_hour_utc,
            qotd_last_posted AS "qotd_last_posted: jiff_sqlx::Date",
            trivia_reveal_secs,
            trivia_review_channel_id,
            trivia_review_correct,
            trivia_weekly_role_id,
            trivia_monthly_role_id
        FROM party_settings
        WHERE guild_id = $1 AND application_id = $2"#,
        guild_id,
        application_id
    )
    .fetch_optional(pool)
    .await?;

    Ok(row.map_or_else(
        || PartySettings::empty(guild_id, application_id),
        PartySettings::from,
    ))
}

pub async fn list_qotd(
    pool: &PgPool,
    application_id: i64,
) -> Result<Vec<PartySettings>> {
    let rows = sqlx::query_as!(
        SettingsRow,
        r#"SELECT
            guild_id,
            application_id,
            disabled_kinds,
            qotd_channel_id,
            qotd_hour_utc,
            qotd_last_posted AS "qotd_last_posted: jiff_sqlx::Date",
            trivia_reveal_secs,
            trivia_review_channel_id,
            trivia_review_correct,
            trivia_weekly_role_id,
            trivia_monthly_role_id
        FROM party_settings
        WHERE application_id = $1
            AND qotd_channel_id IS NOT NULL
            AND qotd_hour_utc IS NOT NULL
        ORDER BY guild_id"#,
        application_id
    )
    .fetch_all(pool)
    .await?;

    Ok(rows.into_iter().map(PartySettings::from).collect())
}

pub async fn claim_qotd(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    today: Date,
) -> Result<bool> {
    let result = sqlx::query!(
        "UPDATE party_settings SET qotd_last_posted = $3::text::date
        WHERE guild_id = $1 AND application_id = $2
            AND (qotd_last_posted IS NULL OR qotd_last_posted < $3::text::date)",
        guild_id,
        application_id,
        today.to_string()
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn release_qotd(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    today: Date,
    previous: Option<Date>,
) -> Result<()> {
    sqlx::query!(
        "UPDATE party_settings SET qotd_last_posted = $4::text::date
        WHERE guild_id = $1 AND application_id = $2
            AND qotd_last_posted = $3::text::date",
        guild_id,
        application_id,
        today.to_string(),
        previous.map(|date| date.to_string())
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_qotd_posted(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    today: Date,
) -> Result<bool> {
    let result = sqlx::query!(
        "UPDATE party_settings SET qotd_last_posted = $3::text::date
        WHERE guild_id = $1 AND application_id = $2",
        guild_id,
        application_id,
        today.to_string()
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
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
            (guild_id, application_id, disabled_kinds, qotd_channel_id, qotd_hour_utc, qotd_last_posted,
            trivia_reveal_secs, trivia_review_channel_id, trivia_weekly_role_id, trivia_monthly_role_id,
            trivia_review_correct)
        VALUES ($1, $2, $3, $4, $5, $6::text::date, $7, $8, $9, $10, $11)
        ON CONFLICT (guild_id, application_id) DO UPDATE SET
            disabled_kinds = EXCLUDED.disabled_kinds,
            qotd_channel_id = EXCLUDED.qotd_channel_id,
            qotd_hour_utc = EXCLUDED.qotd_hour_utc,
            qotd_last_posted = EXCLUDED.qotd_last_posted,
            trivia_reveal_secs = EXCLUDED.trivia_reveal_secs,
            trivia_review_channel_id = EXCLUDED.trivia_review_channel_id,
            trivia_weekly_role_id = EXCLUDED.trivia_weekly_role_id,
            trivia_monthly_role_id = EXCLUDED.trivia_monthly_role_id,
            trivia_review_correct = EXCLUDED.trivia_review_correct",
        settings.guild_id,
        settings.application_id,
        &disabled,
        settings.qotd_channel_id,
        settings.qotd_hour_utc,
        last_posted,
        settings.trivia.reveal_secs,
        settings.trivia.review_channel_id,
        settings.trivia.weekly_role_id,
        settings.trivia.monthly_role_id,
        settings.trivia.review_correct
    )
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn set_disabled_kinds(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    disabled: &[PromptKind],
) -> Result<()> {
    let disabled: Vec<String> = PromptKind::ALL
        .into_iter()
        .filter(|kind| disabled.contains(kind))
        .map(|kind| kind.as_str().to_owned())
        .collect();

    let mut tx = pool.begin().await?;
    ensure_guild(&mut tx, guild_id).await?;

    sqlx::query!(
        "INSERT INTO party_settings (guild_id, application_id, disabled_kinds)
        VALUES ($1, $2, $3)
        ON CONFLICT (guild_id, application_id) DO UPDATE SET
            disabled_kinds = EXCLUDED.disabled_kinds",
        guild_id,
        application_id,
        &disabled
    )
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn set_qotd(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    channel_id: Option<i64>,
    hour_utc: Option<i16>,
) -> Result<()> {
    if hour_utc.is_some_and(|hour| !(0..=23).contains(&hour)) {
        return Err(PartyError::InvalidQotdHour);
    }
    if let Some(channel) = channel_id.filter(|channel| *channel <= 0) {
        return Err(PartyError::UnknownValue {
            field: "channel",
            value: channel.to_string(),
        });
    }

    let mut tx = pool.begin().await?;
    ensure_guild(&mut tx, guild_id).await?;

    sqlx::query!(
        "INSERT INTO party_settings (guild_id, application_id, qotd_channel_id, qotd_hour_utc)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (guild_id, application_id) DO UPDATE SET
            qotd_channel_id = EXCLUDED.qotd_channel_id,
            qotd_hour_utc = EXCLUDED.qotd_hour_utc",
        guild_id,
        application_id,
        channel_id,
        hour_utc
    )
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

pub(crate) async fn ensure_guild(
    tx: &mut Transaction<'_, Postgres>,
    guild_id: i64,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO guilds (id) VALUES ($1) ON CONFLICT DO NOTHING",
        guild_id
    )
    .execute(&mut **tx)
    .await?;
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
