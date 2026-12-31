use jiff::civil::Date;
use sqlx::{PgExecutor, PgPool};
use zayden_app::config::{Area, Field, Shown, changes};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;

use crate::error::{DiscoverError, Result};

const AREA: Area = Area::new("Discover");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverSettings {
    pub guild_id: i64,
    pub chess_channel_id: Option<i64>,
    pub chess_hour_utc: i16,
    pub chess_last_posted: Option<Date>,
    pub freegames_channel_id: Option<i64>,
    pub freegames_seen_ids: Vec<i64>,
}

impl DiscoverSettings {
    #[must_use]
    pub const fn empty(guild_id: i64) -> Self {
        Self {
            guild_id,
            chess_channel_id: None,
            chess_hour_utc: 12,
            chess_last_posted: None,
            freegames_channel_id: None,
            freegames_seen_ids: Vec::new(),
        }
    }

    #[must_use]
    pub fn shown(&self) -> Vec<Field> {
        let hour = format_args!("{:02}:00 UTC", self.chess_hour_utc);
        vec![
            ("Daily chess puzzle channel", Shown::channel(self.chess_channel_id)),
            ("Daily chess puzzle hour", Shown::plain(hour)),
            ("Free games channel", Shown::channel(self.freegames_channel_id)),
        ]
    }
}

struct SettingsRow {
    guild_id: i64,
    chess_channel_id: Option<i64>,
    chess_hour_utc: i16,
    chess_last_posted: Option<jiff_sqlx::Date>,
    freegames_channel_id: Option<i64>,
    freegames_seen_ids: Vec<i64>,
}

impl From<SettingsRow> for DiscoverSettings {
    fn from(row: SettingsRow) -> Self {
        Self {
            guild_id: row.guild_id,
            chess_channel_id: row.chess_channel_id,
            chess_hour_utc: row.chess_hour_utc,
            chess_last_posted: row.chess_last_posted.map(jiff_sqlx::Date::to_jiff),
            freegames_channel_id: row.freegames_channel_id,
            freegames_seen_ids: row.freegames_seen_ids,
        }
    }
}

pub async fn get(
    executor: impl PgExecutor<'_>,
    guild_id: i64,
) -> Result<DiscoverSettings> {
    let row = sqlx::query_as!(
        SettingsRow,
        r#"SELECT
            guild_id,
            chess_channel_id,
            chess_hour_utc,
            chess_last_posted AS "chess_last_posted: jiff_sqlx::Date",
            freegames_channel_id,
            freegames_seen_ids
        FROM discover_settings
        WHERE guild_id = $1"#,
        guild_id
    )
    .fetch_optional(executor)
    .await?;

    Ok(row.map_or_else(|| DiscoverSettings::empty(guild_id), DiscoverSettings::from))
}

pub async fn set_chess(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    hour: Option<i16>,
    by: Editor,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild_id).await?;
    let old = get(&mut *tx, guild_id).await?;
    ensure_guild(&mut *tx, guild_id).await?;
    sqlx::query!(
        "INSERT INTO discover_settings (guild_id, chess_channel_id, chess_hour_utc)
        VALUES ($1, $2, COALESCE($3::smallint, 12))
        ON CONFLICT (guild_id) DO UPDATE SET
            chess_channel_id = EXCLUDED.chess_channel_id,
            chess_hour_utc = COALESCE($3::smallint, discover_settings.chess_hour_utc)",
        guild_id,
        channel_id,
        hour
    )
    .execute(&mut *tx)
    .await?;
    let new = get(&mut *tx, guild_id).await?;
    AREA.log(&mut tx, guild_id, by, &changes(&old.shown(), &new.shown())).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn clear_chess(pool: &PgPool, guild_id: i64, by: Editor) -> Result<()> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild_id).await?;
    let old = get(&mut *tx, guild_id).await?;
    sqlx::query!(
        "UPDATE discover_settings SET chess_channel_id = NULL WHERE guild_id = $1",
        guild_id
    )
    .execute(&mut *tx)
    .await?;
    let new = get(&mut *tx, guild_id).await?;
    AREA.log(&mut tx, guild_id, by, &changes(&old.shown(), &new.shown())).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn set_freegames(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    by: Editor,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild_id).await?;
    let old = get(&mut *tx, guild_id).await?;
    ensure_guild(&mut *tx, guild_id).await?;
    sqlx::query!(
        "INSERT INTO discover_settings (guild_id, freegames_channel_id)
        VALUES ($1, $2)
        ON CONFLICT (guild_id) DO UPDATE SET
            freegames_channel_id = EXCLUDED.freegames_channel_id",
        guild_id,
        channel_id
    )
    .execute(&mut *tx)
    .await?;
    let new = get(&mut *tx, guild_id).await?;
    AREA.log(&mut tx, guild_id, by, &changes(&old.shown(), &new.shown())).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn clear_freegames(
    pool: &PgPool,
    guild_id: i64,
    by: Editor,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild_id).await?;
    let old = get(&mut *tx, guild_id).await?;
    sqlx::query!(
        "UPDATE discover_settings SET freegames_channel_id = NULL WHERE guild_id = $1",
        guild_id
    )
    .execute(&mut *tx)
    .await?;
    let new = get(&mut *tx, guild_id).await?;
    AREA.log(&mut tx, guild_id, by, &changes(&old.shown(), &new.shown())).await?;
    tx.commit().await?;
    Ok(())
}

/// Only the guilds that `application` serves.
pub async fn list_chess(
    pool: &PgPool,
    application: i64,
) -> Result<Vec<DiscoverSettings>> {
    let rows = sqlx::query_as!(
        SettingsRow,
        r#"SELECT
            guild_id,
            chess_channel_id,
            chess_hour_utc,
            chess_last_posted AS "chess_last_posted: jiff_sqlx::Date",
            freegames_channel_id,
            freegames_seen_ids
        FROM discover_settings
        WHERE chess_channel_id IS NOT NULL
            AND serving_application(guild_id, 'zayden') = $1
        ORDER BY guild_id"#,
        application
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(DiscoverSettings::from).collect())
}

/// Only the guilds that `application` serves.
pub async fn list_freegames(
    pool: &PgPool,
    application: i64,
) -> Result<Vec<DiscoverSettings>> {
    let rows = sqlx::query_as!(
        SettingsRow,
        r#"SELECT
            guild_id,
            chess_channel_id,
            chess_hour_utc,
            chess_last_posted AS "chess_last_posted: jiff_sqlx::Date",
            freegames_channel_id,
            freegames_seen_ids
        FROM discover_settings
        WHERE freegames_channel_id IS NOT NULL
            AND serving_application(guild_id, 'zayden') = $1
        ORDER BY guild_id"#,
        application
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(DiscoverSettings::from).collect())
}

pub async fn claim_chess(pool: &PgPool, guild_id: i64, today: Date) -> Result<bool> {
    let result = sqlx::query!(
        "UPDATE discover_settings SET chess_last_posted = $2::text::date
        WHERE guild_id = $1
            AND (chess_last_posted IS NULL OR chess_last_posted < $2::text::date)",
        guild_id,
        today.to_string()
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn release_chess(
    pool: &PgPool,
    guild_id: i64,
    today: Date,
    previous: Option<Date>,
) -> Result<()> {
    sqlx::query!(
        "UPDATE discover_settings SET chess_last_posted = $3::text::date
        WHERE guild_id = $1 AND chess_last_posted = $2::text::date",
        guild_id,
        today.to_string(),
        previous.map(|date| date.to_string())
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn claim_freegames(
    pool: &PgPool,
    guild_id: i64,
    expected: &[i64],
    next: &[i64],
) -> Result<bool> {
    let result = sqlx::query!(
        "UPDATE discover_settings SET freegames_seen_ids = $3
        WHERE guild_id = $1 AND freegames_seen_ids = $2",
        guild_id,
        expected,
        next
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn release_freegames(
    pool: &PgPool,
    guild_id: i64,
    claimed: &[i64],
    previous: &[i64],
) -> Result<()> {
    sqlx::query!(
        "UPDATE discover_settings SET freegames_seen_ids = $3
        WHERE guild_id = $1 AND freegames_seen_ids = $2",
        guild_id,
        claimed,
        previous
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub fn validate_hour(hour: i64) -> Result<i16> {
    i16::try_from(hour)
        .ok()
        .filter(|hour| (0..=23).contains(hour))
        .ok_or(DiscoverError::InvalidHour)
}
