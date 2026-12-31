use serenity::all::{ApplicationId, ChannelId};
use sqlx::{PgExecutor, PgPool, Postgres, Transaction};
use zayden_app::config::{Area, Field, Shown, changes};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;
use zayden_core::as_u64;

const AREA: Area = Area::new("Deadlock");

#[derive(Debug, Clone)]
pub struct PatchAnnounceRow {
    pub guild_id: i64,
    pub channel_id: i64,
    pub message: Option<String>,
    pub ping_role_ids: Vec<i64>,
    pub include_news: bool,
}

impl PatchAnnounceRow {
    #[must_use]
    pub const fn channel(&self) -> ChannelId {
        ChannelId::new(as_u64(self.channel_id))
    }

    pub async fn select(
        executor: impl PgExecutor<'_>,
        guild_id: i64,
    ) -> sqlx::Result<Option<Self>> {
        let row = sqlx::query_as!(
            Self,
            r#"
            SELECT guild_id, channel_id, message, ping_role_ids, include_news
            FROM deadlock_patch_announce
            WHERE guild_id = $1
            "#,
            guild_id
        )
        .fetch_optional(executor)
        .await?;

        Ok(row)
    }

    fn shown(row: Option<&Self>) -> Vec<Field> {
        vec![
            ("Announcement channel", Shown::channel(row.map(|row| row.channel_id))),
            ("Message", Shown::hidden(row.and_then(|row| row.message.as_deref()))),
            (
                "Also announce Steam news",
                Shown::switch(row.is_some_and(|row| row.include_news)),
            ),
            (
                "Pinged roles",
                Shown::roles(
                    row.map_or(&[][..], |row| row.ping_role_ids.as_slice()),
                ),
            ),
        ]
    }

    async fn begin(
        pool: &PgPool,
        guild_id: i64,
    ) -> sqlx::Result<(Transaction<'_, Postgres>, Option<Self>)> {
        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild_id).await?;
        let old = Self::select(&mut *tx, guild_id).await?;
        Ok((tx, old))
    }

    async fn finish(
        mut tx: Transaction<'_, Postgres>,
        guild_id: i64,
        old: Option<Self>,
        by: Editor,
    ) -> sqlx::Result<()> {
        let new = Self::select(&mut *tx, guild_id).await?;
        let lines = changes(&Self::shown(old.as_ref()), &Self::shown(new.as_ref()));
        AREA.log(&mut tx, guild_id, by, &lines).await?;
        tx.commit().await
    }

    pub async fn upsert(
        pool: &PgPool,
        guild_id: i64,
        channel_id: i64,
        message: Option<&str>,
        include_news: bool,
        by: Editor,
    ) -> sqlx::Result<()> {
        let (mut tx, old) = Self::begin(pool, guild_id).await?;
        ensure_guild(&mut *tx, guild_id).await?;

        sqlx::query!(
            r#"
            INSERT INTO deadlock_patch_announce (guild_id, channel_id, message, include_news)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (guild_id) DO UPDATE
            SET channel_id = EXCLUDED.channel_id,
                message = EXCLUDED.message,
                include_news = EXCLUDED.include_news,
                updated_at = now()
            "#,
            guild_id,
            channel_id,
            message,
            include_news
        )
        .execute(&mut *tx)
        .await?;

        Self::finish(tx, guild_id, old, by).await
    }

    pub async fn add_ping_role(
        pool: &PgPool,
        guild_id: i64,
        role_id: i64,
        max_roles: i32,
        by: Editor,
    ) -> sqlx::Result<bool> {
        let (mut tx, old) = Self::begin(pool, guild_id).await?;
        let updated = sqlx::query!(
            r#"
            UPDATE deadlock_patch_announce
            SET ping_role_ids = array_append(ping_role_ids, $2),
                updated_at = now()
            WHERE guild_id = $1
              AND NOT ($2 = ANY (ping_role_ids))
              AND cardinality(ping_role_ids) < $3
            "#,
            guild_id,
            role_id,
            max_roles
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        Self::finish(tx, guild_id, old, by).await?;

        Ok(updated > 0)
    }

    pub async fn remove_ping_role(
        pool: &PgPool,
        guild_id: i64,
        role_id: i64,
        by: Editor,
    ) -> sqlx::Result<bool> {
        let (mut tx, old) = Self::begin(pool, guild_id).await?;
        let updated = sqlx::query!(
            r#"
            UPDATE deadlock_patch_announce
            SET ping_role_ids = array_remove(ping_role_ids, $2),
                updated_at = now()
            WHERE guild_id = $1 AND $2 = ANY (ping_role_ids)
            "#,
            guild_id,
            role_id
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        Self::finish(tx, guild_id, old, by).await?;

        Ok(updated > 0)
    }

    pub async fn delete(
        pool: &PgPool,
        guild_id: i64,
        by: Editor,
    ) -> sqlx::Result<bool> {
        let (mut tx, old) = Self::begin(pool, guild_id).await?;
        let deleted = sqlx::query!(
            "DELETE FROM deadlock_patch_announce WHERE guild_id = $1",
            guild_id
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        Self::finish(tx, guild_id, old, by).await?;

        Ok(deleted > 0)
    }
}

#[derive(Debug, Clone)]
pub struct PatchTarget {
    pub row: PatchAnnounceRow,
    pub application_id: ApplicationId,
}

pub async fn targets(pool: &PgPool) -> sqlx::Result<Vec<PatchTarget>> {
    let rows = sqlx::query!(
        r#"
        SELECT a.guild_id, a.channel_id, a.message, a.ping_role_ids, a.include_news,
               delivery_application(a.guild_id, a.delivery_application_id) AS "application_id!"
        FROM deadlock_patch_announce a
        WHERE delivery_application(a.guild_id, a.delivery_application_id) IS NOT NULL
          AND NOT EXISTS (
                SELECT 1 FROM guild_slot_modules m
                WHERE m.guild_id = a.guild_id
                  AND m.slot = 'zayden'
                  AND m.module = 'deadlock'
                  AND NOT m.enabled
            )
        "#
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| PatchTarget {
            row: PatchAnnounceRow {
                guild_id: r.guild_id,
                channel_id: r.channel_id,
                message: r.message,
                ping_role_ids: r.ping_role_ids,
                include_news: r.include_news,
            },
            application_id: ApplicationId::new(as_u64(r.application_id)),
        })
        .collect())
}
