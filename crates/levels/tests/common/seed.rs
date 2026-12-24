use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

async fn seed_user(pool: &PgPool, user: UserId) -> sqlx::Result<()> {
    zayden_app::parents::ensure_user(pool, user.get().cast_signed(), "test").await
}

pub(crate) async fn seed_carryover(
    pool: &PgPool,
    slot: Slot,
    user: UserId,
    total_xp: i64,
) -> sqlx::Result<()> {
    seed_user(pool, user).await?;
    sqlx::query!(
        "INSERT INTO level_carryover (slot, user_id, total_xp, message_count) VALUES ($1, $2, $3, 0)",
        slot.as_str(),
        user.get().cast_signed(),
        total_xp
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub(crate) async fn seed_guild_row(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    user: UserId,
    xp: i32,
    level: i32,
    total_xp: i64,
) -> sqlx::Result<()> {
    seed_user(pool, user).await?;
    zayden_app::parents::ensure_guild(pool, guild.get().cast_signed()).await?;
    sqlx::query!(
        "INSERT INTO guild_levels (slot, guild_id, user_id, xp, level, total_xp, message_count, last_xp)
        VALUES ($1, $2, $3, $4, $5, $6, 1, now() - interval '1 hour')",
        slot.as_str(),
        guild.get().cast_signed(),
        user.get().cast_signed(),
        xp,
        level,
        total_xp
    )
    .execute(pool)
    .await?;
    Ok(())
}
