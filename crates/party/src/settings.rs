use std::sync::Arc;

use jiff::civil::Date;
use sqlx::{PgExecutor, PgPool};
use zayden_app::applications::Slot;
use zayden_app::config::{Area, Field, GuildSettings, Shown, changes};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;

use crate::error::{PartyError, Result};
use crate::kind::PromptKind;

const fn area(slot: Slot) -> Area {
    Area::new("Party games").slot(slot)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartySettings {
    pub guild_id: i64,
    pub slot: Slot,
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
        }
    }
}

impl PartySettings {
    #[must_use]
    pub const fn empty(guild_id: i64, slot: Slot) -> Self {
        Self {
            guild_id,
            slot,
            disabled_kinds: Vec::new(),
            qotd_channel_id: None,
            qotd_hour_utc: None,
            qotd_last_posted: None,
            trivia: TriviaSettings {
                reveal_secs: TriviaSettings::DEFAULT_REVEAL_SECS,
                review_channel_id: None,
                review_correct: false,
            },
        }
    }

    #[must_use]
    pub fn is_enabled(&self, kind: PromptKind) -> bool {
        !self.disabled_kinds.contains(&kind)
    }

    fn shown(&self) -> Vec<Field> {
        let mut fields: Vec<Field> = PromptKind::ALL
            .into_iter()
            .map(|kind| (kind.label(), Shown::switch(self.is_enabled(kind))))
            .collect();
        let time = self.qotd_hour_utc.map_or_else(
            || Shown::plain("none"),
            |hour| Shown::plain(format_args!("{hour:02}:00 UTC")),
        );
        fields.push((
            "Question of the day channel",
            Shown::channel(self.qotd_channel_id),
        ));
        fields.push(("Question of the day time", time));
        fields
    }
}

struct SettingsRow {
    guild_id: i64,
    disabled_kinds: Vec<String>,
    qotd_channel_id: Option<i64>,
    qotd_hour_utc: Option<i16>,
    qotd_last_posted: Option<jiff_sqlx::Date>,
    trivia_reveal_secs: i32,
    trivia_review_channel_id: Option<i64>,
    trivia_review_correct: bool,
}

impl SettingsRow {
    fn into_settings(self, slot: Slot) -> PartySettings {
        let row = self;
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

        PartySettings {
            guild_id: row.guild_id,
            slot,
            disabled_kinds,
            qotd_channel_id: row.qotd_channel_id,
            qotd_hour_utc: row.qotd_hour_utc,
            qotd_last_posted: row.qotd_last_posted.map(jiff_sqlx::Date::to_jiff),
            trivia: TriviaSettings {
                reveal_secs: row.trivia_reveal_secs,
                review_channel_id: row.trivia_review_channel_id,
                review_correct: row.trivia_review_correct,
            },
        }
    }
}

pub async fn get(
    executor: impl PgExecutor<'_>,
    guild_id: i64,
    slot: Slot,
) -> Result<PartySettings> {
    let row = sqlx::query_as!(
        SettingsRow,
        r#"SELECT
            guild_id,
            disabled_kinds,
            qotd_channel_id,
            qotd_hour_utc,
            qotd_last_posted AS "qotd_last_posted: jiff_sqlx::Date",
            trivia_reveal_secs,
            trivia_review_channel_id,
            trivia_review_correct
        FROM party_settings
        WHERE guild_id = $1 AND slot = $2"#,
        guild_id,
        slot.as_str()
    )
    .fetch_optional(executor)
    .await?;

    Ok(row.map_or_else(
        || PartySettings::empty(guild_id, slot),
        |row| row.into_settings(slot),
    ))
}

pub async fn list_qotd(
    pool: &PgPool,
    slot: Slot,
    application_id: i64,
) -> Result<Vec<PartySettings>> {
    let rows = sqlx::query_as!(
        SettingsRow,
        r#"SELECT
            p.guild_id,
            p.disabled_kinds,
            p.qotd_channel_id,
            p.qotd_hour_utc,
            p.qotd_last_posted AS "qotd_last_posted: jiff_sqlx::Date",
            p.trivia_reveal_secs,
            p.trivia_review_channel_id,
            p.trivia_review_correct
        FROM party_settings p
        WHERE p.slot = $1
            AND p.qotd_channel_id IS NOT NULL
            AND p.qotd_hour_utc IS NOT NULL
            AND serving_application(p.guild_id, $1) = $2
            AND NOT EXISTS (
                SELECT 1 FROM guild_slot_modules m
                WHERE m.guild_id = p.guild_id AND m.slot = $1
                    AND m.module = 'party' AND NOT m.enabled
            )
        ORDER BY p.guild_id"#,
        slot.as_str(),
        application_id
    )
    .fetch_all(pool)
    .await?;

    Ok(rows.into_iter().map(|row| row.into_settings(slot)).collect())
}

pub async fn claim_qotd(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    today: Date,
) -> Result<bool> {
    let result = sqlx::query!(
        "UPDATE party_settings SET qotd_last_posted = $3::text::date
        WHERE guild_id = $1 AND slot = $2
            AND (qotd_last_posted IS NULL OR qotd_last_posted < $3::text::date)",
        guild_id,
        slot.as_str(),
        today.to_string()
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn release_qotd(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    today: Date,
    previous: Option<Date>,
) -> Result<()> {
    sqlx::query!(
        "UPDATE party_settings SET qotd_last_posted = $4::text::date
        WHERE guild_id = $1 AND slot = $2
            AND qotd_last_posted = $3::text::date",
        guild_id,
        slot.as_str(),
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
    slot: Slot,
    today: Date,
) -> Result<bool> {
    let result = sqlx::query!(
        "UPDATE party_settings SET qotd_last_posted = $3::text::date
        WHERE guild_id = $1 AND slot = $2",
        guild_id,
        slot.as_str(),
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
            (guild_id, slot, disabled_kinds, qotd_channel_id, qotd_hour_utc, qotd_last_posted,
            trivia_reveal_secs, trivia_review_channel_id, trivia_review_correct)
        VALUES ($1, $2, $3, $4, $5, $6::text::date, $7, $8, $9)
        ON CONFLICT (guild_id, slot) DO UPDATE SET
            disabled_kinds = EXCLUDED.disabled_kinds,
            qotd_channel_id = EXCLUDED.qotd_channel_id,
            qotd_hour_utc = EXCLUDED.qotd_hour_utc,
            qotd_last_posted = EXCLUDED.qotd_last_posted,
            trivia_reveal_secs = EXCLUDED.trivia_reveal_secs,
            trivia_review_channel_id = EXCLUDED.trivia_review_channel_id,
            trivia_review_correct = EXCLUDED.trivia_review_correct",
        settings.guild_id,
        settings.slot.as_str(),
        &disabled,
        settings.qotd_channel_id,
        settings.qotd_hour_utc,
        last_posted,
        settings.trivia.reveal_secs,
        settings.trivia.review_channel_id,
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
    slot: Slot,
    disabled: &[PromptKind],
    by: Editor,
) -> Result<()> {
    let disabled: Vec<String> = PromptKind::ALL
        .into_iter()
        .filter(|kind| disabled.contains(kind))
        .map(|kind| kind.as_str().to_owned())
        .collect();

    let area = area(slot);
    let mut tx = pool.begin().await?;
    area.lock(&mut tx, guild_id).await?;
    let old = get(&mut *tx, guild_id, slot).await?;
    ensure_guild(&mut *tx, guild_id).await?;

    sqlx::query!(
        "INSERT INTO party_settings (guild_id, slot, disabled_kinds)
        VALUES ($1, $2, $3)
        ON CONFLICT (guild_id, slot) DO UPDATE SET
            disabled_kinds = EXCLUDED.disabled_kinds",
        guild_id,
        slot.as_str(),
        &disabled
    )
    .execute(&mut *tx)
    .await?;

    let new = get(&mut *tx, guild_id, slot).await?;
    area.log(&mut tx, guild_id, by, &changes(&old.shown(), &new.shown())).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn set_qotd(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    channel_id: Option<i64>,
    hour_utc: Option<i16>,
    by: Editor,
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

    let area = area(slot);
    let mut tx = pool.begin().await?;
    area.lock(&mut tx, guild_id).await?;
    let old = get(&mut *tx, guild_id, slot).await?;
    ensure_guild(&mut *tx, guild_id).await?;

    sqlx::query!(
        "INSERT INTO party_settings (guild_id, slot, qotd_channel_id, qotd_hour_utc)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (guild_id, slot) DO UPDATE SET
            qotd_channel_id = EXCLUDED.qotd_channel_id,
            qotd_hour_utc = EXCLUDED.qotd_hour_utc",
        guild_id,
        slot.as_str(),
        channel_id,
        hour_utc
    )
    .execute(&mut *tx)
    .await?;

    let new = get(&mut *tx, guild_id, slot).await?;
    area.log(&mut tx, guild_id, by, &changes(&old.shown(), &new.shown())).await?;
    tx.commit().await?;
    Ok(())
}

pub struct SettingsCache {
    cache: GuildSettings<(i64, Slot), Arc<PartySettings>>,
}

impl SettingsCache {
    #[must_use]
    pub fn new() -> Self {
        Self { cache: GuildSettings::new(10_000) }
    }

    pub async fn get(
        &self,
        pool: &PgPool,
        guild_id: i64,
        slot: Slot,
    ) -> Result<Arc<PartySettings>> {
        let key = (guild_id, slot);
        if let Some(settings) = self.cache.get(&key).await {
            return Ok(settings);
        }

        let settings = Arc::new(get(pool, guild_id, slot).await?);
        self.cache.insert(key, Arc::clone(&settings)).await;
        Ok(settings)
    }

    pub async fn put(&self, pool: &PgPool, settings: PartySettings) -> Result<()> {
        upsert(pool, &settings).await?;
        self.invalidate(settings.guild_id, settings.slot).await;
        Ok(())
    }

    pub async fn invalidate(&self, guild_id: i64, slot: Slot) {
        self.cache.invalidate(&(guild_id, slot)).await;
    }
}

impl Default for SettingsCache {
    fn default() -> Self {
        Self::new()
    }
}
