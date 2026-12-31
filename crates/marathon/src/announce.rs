use serenity::all::ApplicationId;
use sqlx::{PgExecutor, PgPool};
use zayden_app::config::{Area, Field, Shown, changes};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;
use zayden_core::as_u64;

use crate::error::Result;

const AREA: Area = Area::new("Marathon");

fn shown(channel_id: Option<i64>) -> [Field; 1] {
    [("Announcement channel", Shown::channel(channel_id))]
}

#[derive(Debug, Clone)]
pub struct MarathonTarget {
    pub row: MarathonAnnounceRow,
    pub application_id: ApplicationId,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MarathonAnnounceRow {
    pub guild_id: i64,
    pub channel_id: i64,
    pub last_rotation: Option<String>,
}

impl MarathonAnnounceRow {
    pub async fn select(
        executor: impl PgExecutor<'_>,
        guild_id: i64,
    ) -> Result<Option<Self>> {
        let row = sqlx::query_as!(
            Self,
            "SELECT guild_id, channel_id, last_rotation FROM marathon_announce WHERE guild_id = $1",
            guild_id
        )
        .fetch_optional(executor)
        .await?;

        Ok(row)
    }

    pub async fn upsert(
        pool: &PgPool,
        guild_id: i64,
        channel_id: i64,
        by: Editor,
    ) -> Result<Self> {
        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild_id).await?;
        let old = Self::select(&mut *tx, guild_id).await?.map(|row| row.channel_id);
        ensure_guild(&mut *tx, guild_id).await?;
        let row = sqlx::query_as!(
            Self,
            r#"
            INSERT INTO marathon_announce (guild_id, channel_id)
            VALUES ($1, $2)
            ON CONFLICT (guild_id) DO UPDATE SET channel_id = EXCLUDED.channel_id
            RETURNING guild_id, channel_id, last_rotation
            "#,
            guild_id,
            channel_id
        )
        .fetch_one(&mut *tx)
        .await?;
        let lines = changes(&shown(old), &shown(Some(row.channel_id)));
        AREA.log(&mut tx, guild_id, by, &lines).await?;
        tx.commit().await?;

        Ok(row)
    }

    pub async fn delete(pool: &PgPool, guild_id: i64, by: Editor) -> Result<()> {
        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild_id).await?;
        let old = sqlx::query_scalar!(
            "DELETE FROM marathon_announce WHERE guild_id = $1 RETURNING channel_id",
            guild_id
        )
        .fetch_optional(&mut *tx)
        .await?;
        let lines = changes(&shown(old), &shown(None));
        AREA.log(&mut tx, guild_id, by, &lines).await?;
        tx.commit().await?;

        Ok(())
    }

    pub async fn all(pool: &PgPool) -> Result<Vec<Self>> {
        let rows = sqlx::query_as!(
            Self,
            "SELECT guild_id, channel_id, last_rotation FROM marathon_announce"
        )
        .fetch_all(pool)
        .await?;

        Ok(rows)
    }

    pub async fn targets(pool: &PgPool) -> Result<Vec<MarathonTarget>> {
        let rows = sqlx::query!(
            r#"
            SELECT a.guild_id, a.channel_id, a.last_rotation,
                   delivery_application(a.guild_id, a.delivery_application_id) AS "application_id!"
            FROM marathon_announce a
            WHERE delivery_application(a.guild_id, a.delivery_application_id) IS NOT NULL
            "#
        )
        .fetch_all(pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| MarathonTarget {
                row: Self {
                    guild_id: r.guild_id,
                    channel_id: r.channel_id,
                    last_rotation: r.last_rotation,
                },
                application_id: ApplicationId::new(as_u64(r.application_id)),
            })
            .collect())
    }

    pub async fn set_last_rotation(
        pool: &PgPool,
        guild_id: i64,
        last_rotation: &str,
    ) -> Result<()> {
        sqlx::query!(
            "UPDATE marathon_announce SET last_rotation = $2 WHERE guild_id = $1",
            guild_id,
            last_rotation
        )
        .execute(pool)
        .await?;

        Ok(())
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct NewsSeenRow {
    pub source: String,
    pub last_id: Option<String>,
}

impl NewsSeenRow {
    pub async fn get(pool: &PgPool, source: &str) -> Result<Option<Self>> {
        let row = sqlx::query_as!(
            Self,
            "SELECT source, last_id FROM marathon_news_seen WHERE source = $1",
            source
        )
        .fetch_optional(pool)
        .await?;

        Ok(row)
    }

    pub async fn set_last_id(
        pool: &PgPool,
        source: &str,
        last_id: &str,
    ) -> Result<()> {
        sqlx::query!(
            r#"
            INSERT INTO marathon_news_seen (source, last_id)
            VALUES ($1, $2)
            ON CONFLICT (source) DO UPDATE SET last_id = EXCLUDED.last_id, updated_at = now()
            "#,
            source,
            last_id
        )
        .execute(pool)
        .await?;

        Ok(())
    }
}
