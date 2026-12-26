use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use contracts::eligibility::RewardRules;
use contracts::{
    Activity,
    ActivityCx,
    ActivityEvent,
    ActivitySink,
    Bump,
    ContractError,
};
use jiff::Timestamp;
use moka::future::Cache;
use serenity::all::{GuildId, Http, UserId};
use serenity::http::StatusCode;
use sqlx::{PgConnection, PgPool};
use tracing::debug;
use zayden_app::applications::Slot;
use zayden_app::{ledger, receipts};
use zayden_core::{Capabilities, as_i64};

use crate::award::{Accrued, LevelUps, Member};
use crate::blocked::BlockedChannels;
use crate::projection::XP;
use crate::{Terms, XpSource, activity_xp, percentages};

const CONSUMER: &str = "levels";
const CACHE_CAPACITY: u64 = 10_000;
const JOINED_TTL: Duration = Duration::from_hours(1);
const ACTIVE_TTL: Duration = Duration::from_mins(10);

/// Pays XP for what members do in other modules.
pub(crate) struct LevelsActivity {
    blocked: Arc<BlockedChannels>,
    joined: Cache<(GuildId, UserId), Timestamp>,
    active: Cache<(GuildId, Slot), i64>,
}

impl LevelsActivity {
    pub(crate) fn new(blocked: Arc<BlockedChannels>) -> Self {
        Self {
            blocked,
            joined: Cache::builder()
                .max_capacity(CACHE_CAPACITY)
                .time_to_live(JOINED_TTL)
                .build(),
            active: Cache::builder()
                .max_capacity(CACHE_CAPACITY)
                .time_to_live(ACTIVE_TTL)
                .build(),
        }
    }

    /// Whether the server's rules let this event earn XP.
    async fn accepts(
        &self,
        cx: &ActivityCx<'_>,
        ev: &ActivityEvent,
    ) -> Result<bool, ContractError> {
        let pool = &cx.app.db;
        let member = Member { slot: ev.slot, guild: ev.guild, user: ev.user };
        if member.is_restricted(pool).await? {
            return Ok(false);
        }
        let rules = RewardRules::load(pool, as_i64(ev.guild.get())).await?;
        if !rules.accepts_account(ev.user, ev.at) {
            return Ok(false);
        }
        if let Some(channel) = ev.channel
            && self.blocked.covers(pool, cx.http, ev.guild, channel).await
        {
            return Ok(false);
        }
        if rules.min_member_days == 0 {
            return Ok(true);
        }
        let joined = self.joined_at(cx.http, ev.guild, ev.user).await?;
        Ok(joined.is_some_and(|joined| rules.accepts_member(joined, ev.at)))
    }

    /// `None` for someone who isn't a member; other failures are worth retrying.
    async fn joined_at(
        &self,
        http: &Http,
        guild: GuildId,
        user: UserId,
    ) -> Result<Option<Timestamp>, ContractError> {
        if let Some(joined) = self.joined.get(&(guild, user)).await {
            return Ok(Some(joined));
        }
        match http.get_member(guild, user).await {
            Ok(member) => {
                let Some(joined) = member.joined_at else {
                    return Ok(None);
                };
                self.joined.insert((guild, user), *joined).await;
                Ok(Some(*joined))
            },
            Err(serenity::Error::Http(error))
                if error.status_code() == Some(StatusCode::NOT_FOUND) =>
            {
                debug!(
                    guild_id = %guild,
                    user_id = %user,
                    %error,
                    "not a member; skipping activity XP"
                );
                Ok(None)
            },
            Err(error) => Err(ContractError::Other(Box::new(error))),
        }
    }

    async fn active_members(
        &self,
        pool: &PgPool,
        guild: GuildId,
        slot: Slot,
    ) -> sqlx::Result<i64> {
        if let Some(active) = self.active.get(&(guild, slot)).await {
            return Ok(active);
        }
        let active = sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM guild_levels
            WHERE slot = $1 AND guild_id = $2 AND last_xp > now() - interval '7 days'"#,
            slot.as_str(),
            as_i64(guild.get())
        )
        .fetch_one(pool)
        .await?;
        self.active.insert((guild, slot), active).await;
        Ok(active)
    }
}

#[async_trait]
impl ActivitySink for LevelsActivity {
    fn wants(&self, _kind: Activity) -> bool {
        true
    }

    async fn on_activity(
        &self,
        cx: &ActivityCx<'_>,
        ev: &ActivityEvent,
    ) -> Result<(), ContractError> {
        let pool = &cx.app.db;
        let (source, units) = XpSource::of(ev.kind);
        let percent = percentages(pool, as_i64(ev.guild.get()))
            .await?
            .into_iter()
            .find_map(|(found, percent)| (found == source).then_some(percent))
            .unwrap_or_default();
        if units == 0 || percent == 0 || !self.accepts(cx, ev).await? {
            return Ok(());
        }

        let grant = Grant {
            member: Member { slot: ev.slot, guild: ev.guild, user: ev.user },
            key: &ev.key,
            source,
            units,
            percent,
            active: self.active_members(pool, ev.guild, ev.slot).await?,
        };
        grant.pay(pool, cx.caps).await?;
        Ok(())
    }
}

struct Grant<'a> {
    member: Member,
    key: &'a str,
    source: XpSource,
    units: i64,
    percent: i16,
    active: i64,
}

impl Grant<'_> {
    /// One transaction. It locks the member first and the server's daily total,
    /// which every member shares, as late as possible.
    async fn pay(&self, pool: &PgPool, caps: &Capabilities) -> sqlx::Result<()> {
        let member = self.member;
        let mut tx = pool.begin().await?;
        member.lock(&mut tx).await?;
        let new = receipts::claim(
            &mut tx,
            CONSUMER,
            member.slot,
            member.user_id(),
            self.key,
        )
        .await?;
        if !new {
            return tx.rollback().await;
        }
        member.ensure(&mut tx).await?;

        let xp = activity_xp(self.source, Terms {
            units: self.units,
            taken: self.take_units(&mut tx).await?,
            earned: self.earned_today(&mut tx).await?,
            active: self.active,
            percent: self.percent,
        });
        let accrued = self.accrue(&mut tx, xp).await?;
        let level_ups = LevelUps::apply(&mut tx, member, accrued, xp).await?;
        self.raise_earned(&mut tx, xp).await?;
        level_ups.announce(&mut tx, caps).await?;
        tx.commit().await
    }

    /// Counts the units and returns how many the member took before today.
    async fn take_units(&self, conn: &mut PgConnection) -> sqlx::Result<i64> {
        let slot = self.member.slot.as_str();
        let user = self.member.user_id();
        let total = sqlx::query_scalar!(
            r#"INSERT INTO reward_counters AS c (slot, user_id, source, day, n)
            VALUES ($1, $2, $3, (now() AT TIME ZONE 'UTC')::date, $4::bigint)
            ON CONFLICT (slot, user_id, source, day) DO UPDATE SET n = c.n + EXCLUDED.n
            RETURNING n::bigint AS "n!""#,
            slot,
            user,
            self.source.key(),
            self.units
        )
        .fetch_one(&mut *conn)
        .await?;
        sqlx::query!(
            "DELETE FROM reward_counters
            WHERE slot = $1 AND user_id = $2 AND day < (now() AT TIME ZONE 'UTC')::date",
            slot,
            user
        )
        .execute(conn)
        .await?;
        Ok(total - self.units)
    }

    async fn earned_today(&self, conn: &mut PgConnection) -> sqlx::Result<i64> {
        let earned = sqlx::query_scalar!(
            "SELECT earned FROM guild_reward_days
            WHERE guild_id = $1 AND slot = $2 AND day = (now() AT TIME ZONE 'UTC')::date",
            self.member.guild_id(),
            self.member.slot.as_str()
        )
        .fetch_optional(conn)
        .await?;
        Ok(earned.unwrap_or(0))
    }

    /// Leaves `last_xp` and `message_count` alone: they belong to the message gate.
    async fn accrue(
        &self,
        conn: &mut PgConnection,
        xp: i64,
    ) -> sqlx::Result<Accrued> {
        let accrued = sqlx::query_as!(
            Accrued,
            "INSERT INTO guild_levels AS l (slot, guild_id, user_id, xp, total_xp)
            VALUES ($1, $2, $3, $4::bigint, $4::bigint)
            ON CONFLICT (slot, guild_id, user_id) DO UPDATE
            SET xp = l.xp + EXCLUDED.xp, total_xp = l.total_xp + EXCLUDED.total_xp
            RETURNING xp, level",
            self.member.slot.as_str(),
            self.member.guild_id(),
            self.member.user_id(),
            xp
        )
        .fetch_one(&mut *conn)
        .await?;
        let member = self.member;
        ledger::add(conn, member.slot, Some(member.guild_id()), None, &[Bump {
            user: member.user_id(),
            stat: XP,
            amount: xp,
        }])
        .await?;
        Ok(accrued)
    }

    async fn raise_earned(
        &self,
        conn: &mut PgConnection,
        xp: i64,
    ) -> sqlx::Result<()> {
        let guild = self.member.guild_id();
        let slot = self.member.slot.as_str();
        sqlx::query!(
            "INSERT INTO guild_reward_days AS d (guild_id, slot, day, earned)
            VALUES ($1, $2, (now() AT TIME ZONE 'UTC')::date, $3)
            ON CONFLICT (guild_id, slot, day) DO UPDATE SET earned = d.earned + EXCLUDED.earned",
            guild,
            slot,
            xp
        )
        .execute(&mut *conn)
        .await?;
        sqlx::query!(
            "DELETE FROM guild_reward_days
            WHERE guild_id = $1 AND slot = $2 AND day < (now() AT TIME ZONE 'UTC')::date",
            guild,
            slot
        )
        .execute(conn)
        .await?;
        Ok(())
    }
}
