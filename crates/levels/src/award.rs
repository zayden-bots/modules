use std::ops::RangeInclusive;
use std::sync::Arc;

use contracts::levels::level_for_total;
use contracts::{Bump, LevelUp as LevelUpEvent, LevelUpListener};
use serenity::all::{GuildId, UserId};
use sqlx::{Connection, PgConnection, PgExecutor, PgPool};
use tracing::warn;
use zayden_app::applications::Slot;
use zayden_app::ledger;
use zayden_app::parents::{ensure_guild, ensure_user};
use zayden_app::restrictions::{self, Action};
use zayden_core::{Capabilities, Scope, as_i64};

use crate::projection::{MESSAGES, XP};
use crate::{LevelUp, MessageXp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Award {
    pub granted: i32,
    /// The new guild level when this grant raised it.
    pub guild_level: Option<i32>,
    pub global_before: i32,
    pub global_after: i32,
}

/// Whose XP a grant changes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Member {
    pub(crate) slot: Slot,
    pub(crate) guild: GuildId,
    pub(crate) user: UserId,
}

impl Member {
    pub(crate) const fn guild_id(&self) -> i64 {
        as_i64(self.guild.get())
    }

    pub(crate) const fn user_id(&self) -> i64 {
        as_i64(self.user.get())
    }

    pub(crate) async fn is_restricted(
        &self,
        executor: impl PgExecutor<'_>,
    ) -> sqlx::Result<bool> {
        let (guild, user) = (self.guild_id(), self.user_id());
        restrictions::is_restricted(executor, guild, user, Action::Xp).await
    }

    /// Serialises grants per (slot, user) so each global crossing is seen once.
    pub(crate) async fn lock(&self, conn: &mut PgConnection) -> sqlx::Result<()> {
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended('levels:' || $1::text || ':' || $2::bigint::text, 0))",
            self.slot.as_str(),
            self.user_id()
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    pub(crate) async fn ensure(&self, conn: &mut PgConnection) -> sqlx::Result<()> {
        ensure_guild(&mut *conn, self.guild_id()).await?;
        ensure_user(conn, self.user_id(), "PLACEHOLDER").await
    }
}

/// A member's row in a guild right after XP was added to it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Accrued {
    pub(crate) xp: i32,
    pub(crate) level: i32,
}

/// Levels before and after a grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Climb {
    before: i32,
    after: i32,
}

impl Climb {
    /// Each level reached, lowest first.
    const fn reached(self) -> RangeInclusive<i32> {
        self.before + 1..=self.after
    }

    const fn rose(self) -> bool {
        self.after > self.before
    }
}

/// The level-ups of one grant, for the listeners.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LevelUps {
    member: Member,
    guild: Climb,
    global: Climb,
}

impl LevelUps {
    /// Turns the XP of a row the caller just wrote into levels.
    pub(crate) async fn apply(
        conn: &mut PgConnection,
        member: Member,
        accrued: Accrued,
        granted: i64,
    ) -> sqlx::Result<Self> {
        let mut xp = accrued.xp;
        let mut level = accrued.level;
        while let Some(level_up) = LevelUp::check(xp, level) {
            xp -= level_up.threshold;
            level = level_up.new_level();
        }
        let guild = Climb { before: accrued.level, after: level };

        if guild.rose() {
            sqlx::query!(
                "UPDATE guild_levels SET xp = $4, level = $5
                WHERE slot = $1 AND guild_id = $2 AND user_id = $3",
                member.slot.as_str(),
                member.guild_id(),
                member.user_id(),
                xp,
                level
            )
            .execute(&mut *conn)
            .await?;
        }

        let total = sqlx::query_scalar!(
            r#"SELECT total_xp AS "total_xp!" FROM global_levels WHERE slot = $1 AND user_id = $2"#,
            member.slot.as_str(),
            member.user_id()
        )
        .fetch_one(conn)
        .await?;
        let global = Climb {
            before: level_for_total(total - granted).0,
            after: level_for_total(total).0,
        };

        Ok(Self { member, guild, global })
    }

    pub(crate) async fn announce(
        &self,
        conn: &mut PgConnection,
        caps: &Capabilities,
    ) -> sqlx::Result<()> {
        let guild = Some(self.member.guild);
        for (guild, climb) in [(guild, self.guild), (None, self.global)] {
            if !climb.rose() {
                continue;
            }
            let Member { slot, user, .. } = self.member;
            let listeners =
                caps.all::<dyn LevelUpListener>(Scope::new(guild, slot)).await;
            for level in climb.reached() {
                let event = LevelUpEvent { slot, guild, user, level };
                notify(conn, &listeners, &event).await?;
            }
        }
        Ok(())
    }
}

/// Grants one message's XP in `guild` and notifies level-up listeners, all in
/// one transaction. `None` when the per-guild one-minute gate held the grant, or a
/// moderator took XP away from the member.
pub async fn award_message(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    guild_id: GuildId,
    user_id: UserId,
    xp: MessageXp,
) -> sqlx::Result<Option<Award>> {
    let member = Member { slot, guild: guild_id, user: user_id };
    let granted = xp.amount();

    let mut tx = pool.begin().await?;
    member.lock(&mut tx).await?;
    member.ensure(&mut tx).await?;

    let accrued = sqlx::query_as!(
        Accrued,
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
        member.guild_id(),
        member.user_id(),
        granted,
    )
    .fetch_optional(&mut *tx)
    .await?;

    let Some(accrued) = accrued else {
        tx.rollback().await?;
        return Ok(None);
    };
    if member.is_restricted(&mut *tx).await? {
        tx.rollback().await?;
        return Ok(None);
    }

    let bump = |stat, amount| Bump { user: member.user_id(), stat, amount };
    ledger::add(&mut tx, slot, Some(member.guild_id()), None, &[
        bump(XP, i64::from(granted)),
        bump(MESSAGES, 1),
    ])
    .await?;
    let level_ups =
        LevelUps::apply(&mut tx, member, accrued, i64::from(granted)).await?;
    level_ups.announce(&mut tx, caps).await?;
    tx.commit().await?;

    let LevelUps { guild, global, .. } = level_ups;
    Ok(Some(Award {
        granted,
        guild_level: guild.rose().then_some(guild.after),
        global_before: global.before,
        global_after: global.after,
    }))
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
