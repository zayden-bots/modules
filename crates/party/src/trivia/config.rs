use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;

use super::validate_reveal_secs;
use crate::error::{PartyError, Result};
use crate::settings::TriviaSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tier {
    pub points: i32,
    pub role_id: i64,
}

pub const MAX_TIERS: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeriodRoles {
    pub guild_id: i64,
    pub weekly_role_id: Option<i64>,
    pub monthly_role_id: Option<i64>,
}

fn require_positive(field: &'static str, id: Option<i64>) -> Result<()> {
    id.filter(|id| *id <= 0).map_or(Ok(()), |id| {
        Err(PartyError::UnknownValue { field, value: id.to_string() })
    })
}

fn reject_everyone(guild_id: i64, id: Option<i64>) -> Result<()> {
    if id == Some(guild_id) { Err(PartyError::InvalidRole) } else { Ok(()) }
}

async fn lock_guild(tx: &mut sqlx::PgConnection, guild_id: i64) -> Result<()> {
    sqlx::query_scalar!("SELECT id FROM guilds WHERE id = $1 FOR UPDATE", guild_id)
        .fetch_one(tx)
        .await?;
    Ok(())
}

pub async fn save(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    settings: &TriviaSettings,
) -> Result<()> {
    validate_reveal_secs(settings.reveal_secs)?;
    require_positive("channel", settings.review_channel_id)?;
    require_positive("role", settings.weekly_role_id)?;
    require_positive("role", settings.monthly_role_id)?;
    reject_everyone(guild_id, settings.weekly_role_id)?;
    reject_everyone(guild_id, settings.monthly_role_id)?;
    if settings.weekly_role_id.is_some()
        && settings.weekly_role_id == settings.monthly_role_id
    {
        return Err(PartyError::RoleOverlap);
    }

    let mut tx = pool.begin().await?;
    ensure_guild(&mut *tx, guild_id).await?;
    lock_guild(&mut tx, guild_id).await?;

    let tier_roles = sqlx::query_scalar!(
        "SELECT role_id FROM party_trivia_tiers
        WHERE guild_id = $1 AND slot = $2",
        guild_id,
        slot.as_str()
    )
    .fetch_all(&mut *tx)
    .await?;
    if [settings.weekly_role_id, settings.monthly_role_id]
        .into_iter()
        .flatten()
        .any(|role| tier_roles.contains(&role))
    {
        return Err(PartyError::RoleOverlap);
    }

    sqlx::query!(
        "INSERT INTO party_settings
            (guild_id, slot, trivia_reveal_secs, trivia_review_channel_id,
            trivia_review_correct, trivia_weekly_role_id, trivia_monthly_role_id)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        ON CONFLICT (guild_id, slot) DO UPDATE SET
            trivia_reveal_secs = EXCLUDED.trivia_reveal_secs,
            trivia_review_channel_id = EXCLUDED.trivia_review_channel_id,
            trivia_review_correct = EXCLUDED.trivia_review_correct,
            trivia_weekly_role_id = EXCLUDED.trivia_weekly_role_id,
            trivia_monthly_role_id = EXCLUDED.trivia_monthly_role_id",
        guild_id,
        slot.as_str(),
        settings.reveal_secs,
        settings.review_channel_id,
        settings.review_correct,
        settings.weekly_role_id,
        settings.monthly_role_id
    )
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn tiers(pool: &PgPool, guild_id: i64, slot: Slot) -> Result<Vec<Tier>> {
    let rows = sqlx::query!(
        "SELECT points, role_id FROM party_trivia_tiers
        WHERE guild_id = $1 AND slot = $2
        ORDER BY points",
        guild_id,
        slot.as_str()
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| Tier { points: row.points, role_id: row.role_id })
        .collect())
}

pub async fn add_tier(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    tier: Tier,
) -> Result<()> {
    if tier.points <= 0 {
        return Err(PartyError::UnknownValue {
            field: "points",
            value: tier.points.to_string(),
        });
    }
    require_positive("role", Some(tier.role_id))?;
    reject_everyone(guild_id, Some(tier.role_id))?;

    let mut tx = pool.begin().await?;
    ensure_guild(&mut *tx, guild_id).await?;
    lock_guild(&mut tx, guild_id).await?;

    let period_roles = sqlx::query!(
        "SELECT trivia_weekly_role_id, trivia_monthly_role_id FROM party_settings
        WHERE guild_id = $1 AND slot = $2",
        guild_id,
        slot.as_str()
    )
    .fetch_optional(&mut *tx)
    .await?;
    if period_roles.is_some_and(|row| {
        row.trivia_weekly_role_id == Some(tier.role_id)
            || row.trivia_monthly_role_id == Some(tier.role_id)
    }) {
        return Err(PartyError::RoleOverlap);
    }

    let existing = sqlx::query!(
        r#"SELECT count(*) AS "count!",
            COALESCE(bool_or(points = $3), FALSE) AS "has_points!"
        FROM party_trivia_tiers
        WHERE guild_id = $1 AND slot = $2"#,
        guild_id,
        slot.as_str(),
        tier.points
    )
    .fetch_one(&mut *tx)
    .await?;
    if existing.count >= MAX_TIERS && !existing.has_points {
        return Err(PartyError::TooManyTiers);
    }

    sqlx::query!(
        "INSERT INTO party_trivia_tiers (guild_id, slot, points, role_id)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (guild_id, slot, points)
        DO UPDATE SET role_id = EXCLUDED.role_id",
        guild_id,
        slot.as_str(),
        tier.points,
        tier.role_id
    )
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        if error
            .as_database_error()
            .is_some_and(sqlx::error::DatabaseError::is_unique_violation)
        {
            PartyError::TierRoleTaken
        } else {
            PartyError::Database(error)
        }
    })?;

    tx.commit().await?;
    Ok(())
}

pub async fn remove_tier(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    points: i32,
) -> Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM party_trivia_tiers
        WHERE guild_id = $1 AND slot = $2 AND points = $3",
        guild_id,
        slot.as_str(),
        points
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn period_role_guilds(
    pool: &PgPool,
    slot: Slot,
    application_id: i64,
) -> Result<Vec<PeriodRoles>> {
    let rows = sqlx::query!(
        "SELECT p.guild_id, p.trivia_weekly_role_id, p.trivia_monthly_role_id
        FROM party_settings p
        WHERE p.slot = $1
            AND (trivia_weekly_role_id IS NOT NULL
                OR trivia_monthly_role_id IS NOT NULL)
            AND serving_application(p.guild_id, $1) = $2
            AND NOT EXISTS (
                SELECT 1 FROM guild_slot_modules m
                WHERE m.guild_id = p.guild_id AND m.slot = $1
                    AND m.module = 'party' AND NOT m.enabled
            )
        ORDER BY p.guild_id",
        slot.as_str(),
        application_id
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| PeriodRoles {
            guild_id: row.guild_id,
            weekly_role_id: row.trivia_weekly_role_id,
            monthly_role_id: row.trivia_monthly_role_id,
        })
        .collect())
}
