use serenity::all::ApplicationId;
use sqlx::{PgConnection, PgExecutor, PgPool};
use zayden_app::config::{Area, Shown, changes};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;
use zayden_core::as_u64;

const AREA: Area = Area::new("Deadlock");
const LABEL: &str = "Squad channel";

#[derive(Debug, Clone, Copy)]
pub struct SquadChannel {
    pub guild_id: i64,
    pub channel_id: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct SquadTarget {
    pub guild_id: i64,
    pub channel_id: i64,
    pub application_id: ApplicationId,
}

pub async fn select(
    executor: impl PgExecutor<'_>,
    guild_id: i64,
) -> sqlx::Result<Option<SquadChannel>> {
    sqlx::query_as!(
        SquadChannel,
        r#"
        SELECT guild_id, channel_id
        FROM deadlock_squad_channel
        WHERE guild_id = $1
        "#,
        guild_id
    )
    .fetch_optional(executor)
    .await
}

pub async fn upsert(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    by: Editor,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild_id).await?;
    let old = select(&mut *tx, guild_id).await?.map(|old| old.channel_id);
    ensure_guild(&mut *tx, guild_id).await?;

    sqlx::query!(
        r#"
        INSERT INTO deadlock_squad_channel (guild_id, channel_id)
        VALUES ($1, $2)
        ON CONFLICT (guild_id) DO UPDATE
        SET channel_id = EXCLUDED.channel_id,
            updated_at = now()
        "#,
        guild_id,
        channel_id
    )
    .execute(&mut *tx)
    .await?;

    log(&mut tx, guild_id, by, old, Some(channel_id)).await?;
    tx.commit().await
}

pub async fn delete(pool: &PgPool, guild_id: i64, by: Editor) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild_id).await?;
    let old = sqlx::query_scalar!(
        "DELETE FROM deadlock_squad_channel WHERE guild_id = $1
         RETURNING channel_id",
        guild_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    log(&mut tx, guild_id, by, old, None).await?;
    tx.commit().await?;

    Ok(old.is_some())
}

async fn log(
    conn: &mut PgConnection,
    guild_id: i64,
    by: Editor,
    old: Option<i64>,
    new: Option<i64>,
) -> sqlx::Result<()> {
    let lines =
        changes(&[(LABEL, Shown::channel(old))], &[(LABEL, Shown::channel(new))]);
    AREA.log(conn, guild_id, by, &lines).await
}

pub async fn targets_for(
    pool: &PgPool,
    discord_id: i64,
) -> sqlx::Result<Vec<SquadTarget>> {
    let rows = sqlx::query!(
        r#"
        SELECT c.guild_id, c.channel_id,
               delivery_application(c.guild_id, c.delivery_application_id) AS "application_id!"
        FROM deadlock_squad_channel c
        JOIN deadlock_guild_members m
          ON m.guild_id = c.guild_id
         AND m.discord_id = $1
         AND m.squad
        WHERE delivery_application(c.guild_id, c.delivery_application_id) IS NOT NULL
          AND NOT EXISTS (
                SELECT 1 FROM guild_slot_modules gm
                WHERE gm.guild_id = c.guild_id
                  AND gm.slot = 'zayden'
                  AND gm.module = 'deadlock'
                  AND NOT gm.enabled
            )
        ORDER BY c.guild_id
        "#,
        discord_id
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| SquadTarget {
            guild_id: r.guild_id,
            channel_id: r.channel_id,
            application_id: ApplicationId::new(as_u64(r.application_id)),
        })
        .collect())
}
