use jiff::Timestamp;
use jiff::civil::Date;
use serenity::all::{GuildId, RoleId, UserId};
use serenity::http::Http;
use sqlx::PgPool;

use super::config::Tier;
use super::{Period, config, leaderboard, utc_date};
use crate::error::{PartyError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holder {
    pub user_id: Option<i64>,
    pub role_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claim {
    pub previous_start: Option<Date>,
    pub holder: Holder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaleChampion {
    pub guild_id: i64,
    pub period: Period,
    pub user_id: i64,
    pub role_id: i64,
    pub current_role_id: Option<i64>,
}

#[must_use]
pub fn tier_for(points: i64, tiers: &[Tier]) -> Option<Tier> {
    tiers
        .iter()
        .filter(|tier| i64::from(tier.points) <= points)
        .max_by_key(|tier| tier.points)
        .copied()
}

fn snowflake(field: &'static str, id: i64) -> Result<u64> {
    u64::try_from(id)
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| PartyError::UnknownValue { field, value: id.to_string() })
}

fn ignore_missing(result: serenity::Result<()>) -> Result<()> {
    match result {
        Ok(()) => Ok(()),
        Err(serenity::Error::Http(error))
            if error
                .status_code()
                .is_some_and(|status| matches!(status.as_u16(), 403 | 404)) =>
        {
            tracing::debug!(?error, "trivia role change skipped");
            Ok(())
        },
        Err(error) => Err(error.into()),
    }
}

pub async fn sync_tier(
    http: &Http,
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    user_id: i64,
) -> Result<()> {
    let tiers = config::tiers(pool, guild_id, application_id).await?;
    if tiers.is_empty() {
        return Ok(());
    }

    let points =
        leaderboard::points(pool, guild_id, application_id, user_id).await?;
    let target = tier_for(points, &tiers);

    let guild = GuildId::new(snowflake("guild", guild_id)?);
    let user = UserId::new(snowflake("user", user_id)?);
    let member = match http.get_member(guild, user).await {
        Ok(member) => member,
        Err(serenity::Error::Http(error))
            if error.status_code().is_some_and(|status| status.as_u16() == 404) =>
        {
            return Ok(());
        },
        Err(error) => return Err(error.into()),
    };

    for tier in &tiers {
        let role = RoleId::new(snowflake("role", tier.role_id)?);
        let has = member.roles.contains(&role);
        if target.is_some_and(|target| target.role_id == tier.role_id) {
            if !has {
                ignore_missing(
                    http.add_member_role(guild, user, role, Some("Trivia tier"))
                        .await,
                )?;
            }
        } else if has {
            ignore_missing(
                http.remove_member_role(guild, user, role, Some("Trivia tier"))
                    .await,
            )?;
        }
    }
    Ok(())
}

pub async fn claim_champion(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    period: Period,
    period_start: Date,
    role_id: i64,
) -> Result<Option<Claim>> {
    if period == Period::All {
        return Err(PartyError::UnknownValue {
            field: "period",
            value: period.as_str().to_owned(),
        });
    }

    let mut tx = pool.begin().await?;

    let inserted = sqlx::query_scalar!(
        "INSERT INTO party_trivia_champions
            (guild_id, application_id, period, period_start, user_id, role_id)
        VALUES ($1, $2, $3, $4::text::date, NULL, $5)
        ON CONFLICT (guild_id, application_id, period) DO NOTHING
        RETURNING guild_id",
        guild_id,
        application_id,
        period.as_str(),
        period_start.to_string(),
        role_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    if inserted.is_some() {
        tx.commit().await?;
        return Ok(Some(Claim {
            previous_start: None,
            holder: Holder { user_id: None, role_id: None },
        }));
    }

    let current = sqlx::query!(
        r#"SELECT period_start AS "period_start: jiff_sqlx::Date", user_id, role_id
        FROM party_trivia_champions
        WHERE guild_id = $1 AND application_id = $2 AND period = $3
        FOR UPDATE"#,
        guild_id,
        application_id,
        period.as_str()
    )
    .fetch_optional(&mut *tx)
    .await?;

    let Some(current) = current else {
        return Ok(None);
    };
    let previous_start = current.period_start.to_jiff();
    if previous_start >= period_start {
        return Ok(None);
    }

    sqlx::query!(
        "UPDATE party_trivia_champions SET period_start = $4::text::date
        WHERE guild_id = $1 AND application_id = $2 AND period = $3",
        guild_id,
        application_id,
        period.as_str(),
        period_start.to_string()
    )
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(Some(Claim {
        previous_start: Some(previous_start),
        holder: Holder { user_id: current.user_id, role_id: current.role_id },
    }))
}

pub async fn release_champion(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    period: Period,
    previous_start: Option<Date>,
) -> Result<()> {
    if let Some(previous_start) = previous_start {
        sqlx::query!(
            "UPDATE party_trivia_champions SET period_start = $4::text::date
            WHERE guild_id = $1 AND application_id = $2 AND period = $3",
            guild_id,
            application_id,
            period.as_str(),
            previous_start.to_string()
        )
        .execute(pool)
        .await?;
    } else {
        sqlx::query!(
            "DELETE FROM party_trivia_champions
            WHERE guild_id = $1 AND application_id = $2 AND period = $3",
            guild_id,
            application_id,
            period.as_str()
        )
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn set_champion(
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    period: Period,
    user_id: Option<i64>,
    role_id: Option<i64>,
) -> Result<()> {
    sqlx::query!(
        "UPDATE party_trivia_champions SET user_id = $4, role_id = $5
        WHERE guild_id = $1 AND application_id = $2 AND period = $3",
        guild_id,
        application_id,
        period.as_str(),
        user_id,
        role_id
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn stale_champions(
    pool: &PgPool,
    application_id: i64,
) -> Result<Vec<StaleChampion>> {
    let rows = sqlx::query!(
        r#"SELECT c.guild_id, c.period, c.user_id AS "user_id!",
            c.role_id AS "role_id!",
            CASE c.period
                WHEN 'week' THEN s.trivia_weekly_role_id
                ELSE s.trivia_monthly_role_id
            END AS current_role_id
        FROM party_trivia_champions c
        LEFT JOIN party_settings s
            ON s.guild_id = c.guild_id AND s.application_id = c.application_id
        WHERE c.application_id = $1
            AND c.user_id IS NOT NULL
            AND c.role_id IS NOT NULL
            AND c.role_id IS DISTINCT FROM CASE c.period
                WHEN 'week' THEN s.trivia_weekly_role_id
                ELSE s.trivia_monthly_role_id
            END
        ORDER BY c.guild_id, c.period"#,
        application_id
    )
    .fetch_all(pool)
    .await?;

    rows.into_iter()
        .map(|row| {
            Ok(StaleChampion {
                guild_id: row.guild_id,
                period: row.period.parse()?,
                user_id: row.user_id,
                role_id: row.role_id,
                current_role_id: row.current_role_id,
            })
        })
        .collect()
}

async fn clear_stale(
    http: &Http,
    pool: &PgPool,
    application_id: i64,
    stale: &StaleChampion,
) -> Result<()> {
    ignore_missing(
        http.remove_member_role(
            GuildId::new(snowflake("guild", stale.guild_id)?),
            UserId::new(snowflake("user", stale.user_id)?),
            RoleId::new(snowflake("role", stale.role_id)?),
            Some("Trivia champion"),
        )
        .await,
    )?;
    set_champion(
        pool,
        stale.guild_id,
        application_id,
        stale.period,
        None,
        stale.current_role_id,
    )
    .await
}

async fn rotate_one(
    http: &Http,
    pool: &PgPool,
    application_id: i64,
    guild_id: i64,
    period: Period,
    role_id: i64,
    now: Timestamp,
) -> Result<()> {
    let Some((start, end)) = period.previous(now) else {
        return Ok(());
    };
    let start_date = utc_date(start);
    let Some(claim) =
        claim_champion(pool, guild_id, application_id, period, start_date, role_id)
            .await?
    else {
        return Ok(());
    };

    let applied = async {
        let winner =
            leaderboard::top(pool, guild_id, application_id, start, end).await?;
        apply_roles(http, guild_id, role_id, winner, claim.holder).await?;
        set_champion(pool, guild_id, application_id, period, winner, Some(role_id))
            .await
    }
    .await;
    if applied.is_err()
        && let Err(error) = release_champion(
            pool,
            guild_id,
            application_id,
            period,
            claim.previous_start,
        )
        .await
    {
        tracing::warn!(?error, guild_id, "trivia champion release failed");
    }
    applied
}

async fn apply_roles(
    http: &Http,
    guild_id: i64,
    role_id: i64,
    winner: Option<i64>,
    old: Holder,
) -> Result<()> {
    let guild = GuildId::new(snowflake("guild", guild_id)?);

    if let (Some(old_user), Some(old_role)) = (old.user_id, old.role_id)
        && (Some(old_user) != winner || old_role != role_id)
    {
        ignore_missing(
            http.remove_member_role(
                guild,
                UserId::new(snowflake("user", old_user)?),
                RoleId::new(snowflake("role", old_role)?),
                Some("Trivia champion"),
            )
            .await,
        )?;
    }
    if let Some(winner) = winner {
        ignore_missing(
            http.add_member_role(
                guild,
                UserId::new(snowflake("user", winner)?),
                RoleId::new(snowflake("role", role_id)?),
                Some("Trivia champion"),
            )
            .await,
        )?;
    }
    Ok(())
}

pub async fn rotate_champions(
    http: &Http,
    pool: &PgPool,
    application_id: i64,
    now: Timestamp,
) -> Result<()> {
    for stale in stale_champions(pool, application_id).await? {
        if let Err(error) = clear_stale(http, pool, application_id, &stale).await {
            tracing::warn!(
                ?error,
                guild_id = stale.guild_id,
                period = stale.period.as_str(),
                "trivia stale champion cleanup failed"
            );
        }
    }

    for guild in config::period_role_guilds(pool, application_id).await? {
        for (period, role) in [
            (Period::Week, guild.weekly_role_id),
            (Period::Month, guild.monthly_role_id),
        ] {
            let Some(role_id) = role else {
                continue;
            };
            if let Err(error) = rotate_one(
                http,
                pool,
                application_id,
                guild.guild_id,
                period,
                role_id,
                now,
            )
            .await
            {
                tracing::warn!(
                    ?error,
                    guild_id = guild.guild_id,
                    period = period.as_str(),
                    "trivia champion rotation failed"
                );
            }
        }
    }
    Ok(())
}
