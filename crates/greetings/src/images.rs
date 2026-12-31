use serenity::all::GuildId;
use sqlx::PgPool;
use zayden_app::config::{Area, Shown, added, removed};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;
use zayden_core::as_i64;

use crate::error::{GreetingsError, Result};
use crate::kind::GreetingKind;

const AREA: Area = Area::new("Greetings");

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct GreetingImage {
    pub id: i32,
    pub guild_id: i64,
    pub kind: String,
    pub url: String,
}

impl GreetingImage {
    pub const MAX_PER_KIND: i64 = 50;

    pub async fn list(
        pool: &PgPool,
        guild_id: GuildId,
        kind: GreetingKind,
    ) -> Result<Vec<Self>> {
        let rows = sqlx::query_as!(
            Self,
            "SELECT id, guild_id, kind, url
             FROM greeting_images
             WHERE guild_id = $1 AND kind = $2
             ORDER BY id",
            as_i64(guild_id.get()),
            kind.as_str()
        )
        .fetch_all(pool)
        .await?;

        Ok(rows)
    }

    pub async fn add(
        pool: &PgPool,
        guild_id: GuildId,
        kind: GreetingKind,
        url: &str,
        by: Editor,
    ) -> Result<Self> {
        let url = validate_url(url)?;
        let guild_id = as_i64(guild_id.get());

        let mut tx = pool.begin().await?;

        AREA.lock(&mut tx, guild_id).await?;
        ensure_guild(&mut *tx, guild_id).await?;

        sqlx::query!("SELECT id FROM guilds WHERE id = $1 FOR UPDATE", guild_id)
            .fetch_one(&mut *tx)
            .await?;

        let existing = sqlx::query!(
            r#"SELECT count(*) AS "count!"
               FROM greeting_images
               WHERE guild_id = $1 AND kind = $2"#,
            guild_id,
            kind.as_str()
        )
        .fetch_one(&mut *tx)
        .await?;

        if existing.count >= Self::MAX_PER_KIND {
            return Err(GreetingsError::TooManyImages(Self::MAX_PER_KIND));
        }

        let row = sqlx::query_as!(
            Self,
            "INSERT INTO greeting_images (guild_id, kind, url)
             VALUES ($1, $2, $3)
             RETURNING id, guild_id, kind, url",
            guild_id,
            kind.as_str(),
            &url
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            if e.as_database_error()
                .is_some_and(sqlx::error::DatabaseError::is_unique_violation)
            {
                GreetingsError::DuplicateImage
            } else {
                GreetingsError::Sqlx(e)
            }
        })?;

        let line = added(format_args!("{} {}", kind.image_alt(), Shown::code(&url)));
        AREA.log(&mut tx, guild_id, by, &[line]).await?;
        tx.commit().await?;

        Ok(row)
    }

    pub async fn remove(
        pool: &PgPool,
        guild_id: GuildId,
        id: i32,
        by: Editor,
    ) -> Result<bool> {
        let guild_id = as_i64(guild_id.get());
        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild_id).await?;
        let row = sqlx::query!(
            "DELETE FROM greeting_images WHERE id = $1 AND guild_id = $2
             RETURNING kind, url",
            id,
            guild_id
        )
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(row) = &row {
            let what = GreetingKind::parse(&row.kind)
                .map_or("Greeting image", GreetingKind::image_alt);
            let line = removed(format_args!("{what} {}", Shown::code(&row.url)));
            AREA.log(&mut tx, guild_id, by, &[line]).await?;
        }
        tx.commit().await?;

        Ok(row.is_some())
    }
}

pub const MAX_URL_LEN: usize = 2048;

pub fn validate_url(raw: &str) -> Result<String> {
    let url = raw.trim();

    let invalid = || GreetingsError::InvalidUrl(url.to_string());

    if url.len() > MAX_URL_LEN {
        return Err(invalid());
    }

    let Some(rest) = url.strip_prefix("https://") else {
        return Err(invalid());
    };

    if rest.is_empty() {
        return Err(invalid());
    }

    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid());
    }

    Ok(url.to_string())
}
