use contracts::{StatRef, StatSource};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serenity::all::{GuildId, UserId};
use sqlx::{Connection, PgConnection};
use tracing::warn;
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, Scope, as_i64};

use super::{GOAL_REGISTRY, GoalsManager};
use crate::{GamblingManager, Result};

/// What drawing a day's goals needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draw {
    pub day: Date,
    pub coins: i64,
    pub gems: i64,
    pub max_bet: i64,
    /// Ids of the optional goals that fit where the member is.
    pub available: Vec<&'static str>,
}

impl Draw {
    /// Locks the member's goals first. Only the day is read when its set already
    /// exists.
    pub async fn load(
        conn: &mut PgConnection,
        caps: &Capabilities,
        slot: Slot,
        guild: Option<GuildId>,
        user: UserId,
    ) -> Result<Self> {
        GoalsManager::lock(&mut *conn, slot, user).await?;

        let day = Timestamp::now().to_zoned_datetime(TimeZone::UTC).date();
        if GoalsManager::is_drawn(&mut *conn, slot, user, day).await? {
            return Ok(Self { day, ..Self::default() });
        }

        let (coins, gems) = sqlx::query!(
            "SELECT coins, gems FROM gambling WHERE slot = $1 AND user_id = $2",
            slot.as_str(),
            as_i64(user.get())
        )
        .fetch_optional(&mut *conn)
        .await?
        .map_or((0, 0), |wallet| (wallet.coins, wallet.gems));
        let max_bet = GamblingManager::max_bet(&mut *conn, caps, slot, user).await?;
        let available = match guild {
            Some(guild) => available(conn, caps, slot, guild).await?,
            None => Vec::new(),
        };

        Ok(Self { day, coins, gems, max_bet, available })
    }
}

/// The optional goals whose stat someone in the guild already has.
async fn available(
    conn: &mut PgConnection,
    caps: &Capabilities,
    slot: Slot,
    guild: GuildId,
) -> Result<Vec<&'static str>> {
    let sources = caps.all::<dyn StatSource>(Scope::new(Some(guild), slot)).await;

    let mut available = Vec::new();
    for (goal, stat) in GOAL_REGISTRY.optional() {
        let Some((module, source)) = sources
            .iter()
            .find(|(_, source)| source.stats().iter().any(|info| info.key == stat))
        else {
            continue;
        };

        // A failed read would otherwise abort the caller's transaction.
        let mut sp = conn.begin().await?;
        match source.at_least(&mut sp, StatRef { slot, guild, stat }, 1, 0, 1).await
        {
            Ok(users) => {
                sp.commit().await?;
                if !users.is_empty() {
                    available.push(goal);
                }
            },
            Err(error) => {
                warn!(module, %error, stat, "can't tell whether a goal fits here");
                sp.rollback().await?;
            },
        }
    }
    Ok(available)
}
