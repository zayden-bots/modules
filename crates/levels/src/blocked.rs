use sqlx::PgPool;
use zayden_app::parents::ensure_guild;

use crate::LevelsError;

pub const MAX_BLOCKED_CHANNELS: i64 = 50;

pub async fn list(pool: &PgPool, guild_id: i64) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar!(
        "SELECT channel_id FROM guild_xp_blocked_channels
        WHERE guild_id = $1
        ORDER BY channel_id",
        guild_id
    )
    .fetch_all(pool)
    .await
}

pub async fn add(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<bool, LevelsError> {
    let mut tx = pool.begin().await?;

    ensure_guild(&mut *tx, guild_id).await?;

    // Serialises concurrent adds for one guild so the cap cannot be overshot.
    sqlx::query_scalar!("SELECT id FROM guilds WHERE id = $1 FOR UPDATE", guild_id)
        .fetch_one(&mut *tx)
        .await?;

    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT 1 FROM guild_xp_blocked_channels
            WHERE guild_id = $1 AND channel_id = $2
        ) AS "exists!""#,
        guild_id,
        channel_id
    )
    .fetch_one(&mut *tx)
    .await?;

    if exists {
        return Ok(false);
    }

    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM guild_xp_blocked_channels
        WHERE guild_id = $1"#,
        guild_id
    )
    .fetch_one(&mut *tx)
    .await?;

    if count >= MAX_BLOCKED_CHANNELS {
        return Err(LevelsError::BlockedChannelsFull);
    }

    let inserted = sqlx::query!(
        "INSERT INTO guild_xp_blocked_channels (guild_id, channel_id)
        VALUES ($1, $2)
        ON CONFLICT DO NOTHING",
        guild_id,
        channel_id
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;

    tx.commit().await?;

    Ok(inserted)
}

pub async fn remove(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> sqlx::Result<bool> {
    let removed = sqlx::query!(
        "DELETE FROM guild_xp_blocked_channels
        WHERE guild_id = $1 AND channel_id = $2",
        guild_id,
        channel_id
    )
    .execute(pool)
    .await?
    .rows_affected()
        > 0;

    Ok(removed)
}
