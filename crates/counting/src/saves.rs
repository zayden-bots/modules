use gambling::GamblingManager;
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_core::as_u64;

use crate::engine::{
    DEFAULT_GUILD_CAP,
    GUILD_CAP_MAX,
    GUILD_CAP_MIN,
    PERSONAL_CAP_QUARTERS,
    QUARTERS_PER_SAVE,
    SAVE_PRICE_COINS,
};
use crate::error::{CountingError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuildSaves {
    pub quarters: i32,
    pub cap: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Donated {
    pub user_quarters: i32,
    pub guild: GuildSaves,
}

pub async fn user(pool: &PgPool, user_id: i64) -> Result<i32> {
    let quarters = sqlx::query_scalar!(
        "SELECT quarters FROM counting_user_saves WHERE user_id = $1",
        user_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(quarters.unwrap_or(0))
}

pub async fn guild(pool: &PgPool, guild_id: i64) -> Result<GuildSaves> {
    let row = sqlx::query!(
        "SELECT quarters, cap FROM counting_guild_saves WHERE guild_id = $1",
        guild_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map_or(GuildSaves { quarters: 0, cap: DEFAULT_GUILD_CAP }, |row| {
        GuildSaves { quarters: row.quarters, cap: row.cap }
    }))
}

pub async fn refill_if_due<'e, E: sqlx::PgExecutor<'e>>(
    executor: E,
    guild_id: i64,
) -> Result<bool> {
    let refilled = sqlx::query!(
        "INSERT INTO counting_guild_saves (guild_id, quarters, refilled_at)
        SELECT $1, $2, clock_timestamp() WHERE EXISTS (SELECT 1 FROM guilds WHERE id = $1)
        ON CONFLICT (guild_id) DO UPDATE SET quarters = counting_guild_saves.cap * 4, refilled_at = clock_timestamp()
        WHERE counting_guild_saves.refilled_at IS NULL
            OR counting_guild_saves.refilled_at < (date_trunc('month', clock_timestamp() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC')",
        guild_id,
        i32::from(DEFAULT_GUILD_CAP).saturating_mul(QUARTERS_PER_SAVE)
    )
    .execute(executor)
    .await?
    .rows_affected();
    Ok(refilled == 1)
}

pub async fn donate(pool: &PgPool, guild_id: i64, user_id: i64) -> Result<Donated> {
    let mut tx = pool.begin().await?;
    let available = sqlx::query_scalar!(
        "SELECT quarters FROM counting_user_saves WHERE user_id = $1 FOR UPDATE",
        user_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .unwrap_or(0);
    if available < QUARTERS_PER_SAVE {
        return Err(CountingError::NotEnoughSaves);
    }

    sqlx::query!(
        "INSERT INTO guilds (id) VALUES ($1) ON CONFLICT DO NOTHING",
        guild_id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO counting_guild_saves (guild_id) VALUES ($1) ON CONFLICT DO NOTHING",
        guild_id
    )
    .execute(&mut *tx)
    .await?;
    let current = sqlx::query!(
        "SELECT quarters, cap FROM counting_guild_saves WHERE guild_id = $1 FOR UPDATE",
        guild_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if current.quarters.saturating_add(QUARTERS_PER_SAVE)
        > i32::from(current.cap).saturating_mul(QUARTERS_PER_SAVE)
    {
        return Err(CountingError::GuildSavesFull);
    }

    let user_quarters = sqlx::query_scalar!(
        "UPDATE counting_user_saves SET quarters = quarters - $2
        WHERE user_id = $1 RETURNING quarters",
        user_id,
        QUARTERS_PER_SAVE
    )
    .fetch_one(&mut *tx)
    .await?;
    let updated = sqlx::query!(
        "UPDATE counting_guild_saves SET quarters = quarters + $2
        WHERE guild_id = $1 RETURNING quarters, cap",
        guild_id,
        QUARTERS_PER_SAVE
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Donated {
        user_quarters,
        guild: GuildSaves { quarters: updated.quarters, cap: updated.cap },
    })
}

pub async fn set_cap(pool: &PgPool, guild_id: i64, cap: i64) -> Result<GuildSaves> {
    let cap = i16::try_from(cap)
        .ok()
        .filter(|cap| (GUILD_CAP_MIN..=GUILD_CAP_MAX).contains(cap))
        .ok_or(CountingError::InvalidCap)?;
    sqlx::query!(
        "INSERT INTO guilds (id) VALUES ($1) ON CONFLICT DO NOTHING",
        guild_id
    )
    .execute(pool)
    .await?;
    let row = sqlx::query!(
        "INSERT INTO counting_guild_saves (guild_id, cap) VALUES ($1, $2)
        ON CONFLICT (guild_id) DO UPDATE SET
            cap = EXCLUDED.cap,
            quarters = LEAST(counting_guild_saves.quarters, EXCLUDED.cap * 4)
        RETURNING quarters, cap",
        guild_id,
        cap
    )
    .fetch_one(pool)
    .await?;
    Ok(GuildSaves { quarters: row.quarters, cap: row.cap })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bought {
    pub user_quarters: i32,
    pub price: i64,
}

pub async fn buy(pool: &PgPool, user_id: i64) -> Result<Bought> {
    let mut tx = pool.begin().await?;
    sqlx::query!(
        "INSERT INTO counting_user_saves (user_id) VALUES ($1) ON CONFLICT DO NOTHING",
        user_id
    )
    .execute(&mut *tx)
    .await?;
    let row = sqlx::query!(
        r#"SELECT quarters,
            (last_bought IS NOT DISTINCT FROM (now() AT TIME ZONE 'UTC')::date) AS "today!"
        FROM counting_user_saves WHERE user_id = $1 FOR UPDATE"#,
        user_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if row.today {
        return Err(CountingError::SaveBoughtToday);
    }
    if row.quarters.saturating_add(QUARTERS_PER_SAVE) > PERSONAL_CAP_QUARTERS {
        return Err(CountingError::PersonalSavesFull);
    }
    let paid = GamblingManager::take_coins(
        &mut tx,
        UserId::new(as_u64(user_id)),
        SAVE_PRICE_COINS,
    )
    .await?;
    if !paid {
        return Err(CountingError::NotEnoughCoins(SAVE_PRICE_COINS));
    }
    let user_quarters = sqlx::query_scalar!(
        "UPDATE counting_user_saves
        SET quarters = quarters + $2, last_bought = (now() AT TIME ZONE 'UTC')::date
        WHERE user_id = $1 RETURNING quarters",
        user_id,
        QUARTERS_PER_SAVE
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Bought { user_quarters, price: SAVE_PRICE_COINS })
}
