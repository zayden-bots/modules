use std::sync::Arc;

use contracts::levels::level_for_total;
use contracts::{LevelUp as LevelUpEvent, LevelUpListener};
use serenity::all::{GuildId, UserId};
use sqlx::{Connection, PgConnection, PgPool};
use tracing::warn;
use zayden_app::applications::Slot;
use zayden_app::parents::{ensure_guild, ensure_user};
use zayden_core::{Capabilities, Scope, as_i64};

use crate::{LevelUp, MessageXp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Award {
    pub granted: i32,
    /// The new guild level when this grant raised it.
    pub guild_level: Option<i32>,
    pub global_before: i32,
    pub global_after: i32,
}

/// Grants one message's XP in `guild` and notifies level-up listeners, all in
/// one transaction. `None` when the per-guild one-minute gate held the grant.
pub async fn award_message(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    guild_id: GuildId,
    user_id: UserId,
    xp: MessageXp,
) -> sqlx::Result<Option<Award>> {
    let guild = as_i64(guild_id.get());
    let user = as_i64(user_id.get());
    let granted = xp.amount();

    let mut tx = pool.begin().await?;

    // Serialises grants per (slot, user) so each global crossing is seen once.
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('levels:' || $1::text || ':' || $2::bigint::text, 0))",
        slot.as_str(),
        user
    )
    .execute(&mut *tx)
    .await?;

    ensure_guild(&mut *tx, guild).await?;
    ensure_user(&mut *tx, user, "PLACEHOLDER").await?;

    let accrued = sqlx::query!(
        "INSERT INTO guild_levels (slot, guild_id, user_id, xp, total_xp, level, message_count, last_xp)
        VALUES ($1, $2, $3, $4::int, $4::int, 0, 1, now())
        ON CONFLICT (slot, guild_id, user_id) DO UPDATE
        SET xp = guild_levels.xp + $4::int,
            total_xp = guild_levels.total_xp + $4::int,
            message_count = guild_levels.message_count + 1,
            last_xp = now()
        WHERE guild_levels.last_xp <= now() - interval '1 minute'
        RETURNING xp, level;",
        slot.as_str(),
        guild,
        user,
        granted,
    )
    .fetch_optional(&mut *tx)
    .await?;

    let Some(accrued) = accrued else {
        tx.rollback().await?;
        return Ok(None);
    };

    let guild_level = match LevelUp::check(accrued.xp, accrued.level) {
        Some(level_up) => {
            sqlx::query_scalar!(
                "UPDATE guild_levels
                SET xp = xp - $4, level = level + 1
                WHERE slot = $1 AND guild_id = $2 AND user_id = $3 AND level = $5 AND xp >= $4
                RETURNING level;",
                slot.as_str(),
                guild,
                user,
                level_up.threshold,
                level_up.from_level,
            )
            .fetch_optional(&mut *tx)
            .await?
        },
        None => None,
    };

    let total = sqlx::query_scalar!(
        r#"SELECT total_xp AS "total_xp!" FROM global_levels WHERE slot = $1 AND user_id = $2"#,
        slot.as_str(),
        user
    )
    .fetch_one(&mut *tx)
    .await?;

    let (global_before, _) = level_for_total(total - i64::from(granted));
    let (global_after, _) = level_for_total(total);

    if let Some(level) = guild_level {
        let listeners =
            caps.all::<dyn LevelUpListener>(Scope::new(Some(guild_id), slot)).await;
        let event =
            LevelUpEvent { slot, guild: Some(guild_id), user: user_id, level };
        notify(&mut tx, &listeners, &event).await?;
    }

    if global_after > global_before {
        let listeners =
            caps.all::<dyn LevelUpListener>(Scope::new(None, slot)).await;
        for level in (global_before + 1)..=global_after {
            let event = LevelUpEvent { slot, guild: None, user: user_id, level };
            notify(&mut tx, &listeners, &event).await?;
        }
    }

    tx.commit().await?;

    Ok(Some(Award { granted, guild_level, global_before, global_after }))
}

/// Runs each listener in its own savepoint; a failure is logged and undone
/// without touching the grant or the other listeners.
async fn notify(
    conn: &mut PgConnection,
    listeners: &[(&'static str, Arc<dyn LevelUpListener>)],
    event: &LevelUpEvent,
) -> sqlx::Result<()> {
    for (module, listener) in listeners {
        let mut sp = conn.begin().await?;
        match listener.on_level_up(&mut sp, event).await {
            Ok(()) => sp.commit().await?,
            Err(e) => {
                warn!(
                    module,
                    error = %e,
                    user_id = %event.user,
                    level = event.level,
                    global = event.guild.is_none(),
                    "level-up listener failed; rolled back"
                );
                sp.rollback().await?;
            },
        }
    }
    Ok(())
}
