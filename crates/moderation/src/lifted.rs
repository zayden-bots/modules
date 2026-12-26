use jiff::Timestamp;
use jiff_sqlx::ToSqlx;
use serenity::all::audit_log::{Action, AuditLogEntry, MemberAction};
use serenity::all::{GuildId, Http, StatusCode, UserId};
use serenity::nonmax::NonMaxU8;
use sqlx::PgPool;
use zayden_app::config::{ModerationSettingsRow, SettingsStore};
use zayden_core::error::{CoreError, HandlerError};
use zayden_core::{as_i64, serenity_to_jiff};

use crate::BAN_POINTS;
use crate::infraction::points_at;

/// Given for both the ban and the unban, so the unban isn't taken for a lifted ban.
pub const HONEYPOT_REASON: &str = "Honeypot: posted in the honeypot channel";

/// The most audit log entries Discord returns at once.
const PAGE: Option<NonMaxU8> = NonMaxU8::new(100);

#[derive(Clone, Copy)]
pub struct LiftedBans<'a> {
    pub pool: &'a PgPool,
    pub settings: &'a SettingsStore<ModerationSettingsRow>,
    pub me: UserId,
}

impl LiftedBans<'_> {
    pub async fn read(
        self,
        guild_id: GuildId,
        entry: &AuditLogEntry,
    ) -> Result<(), HandlerError> {
        let Some(user_id) = lifted_ban(entry, self.me) else {
            return Ok(());
        };
        let lifted_at = serenity_to_jiff(&entry.id.created_at())
            .map_err(|e| CoreError::Other(e.to_string()))?;
        let settings = self.settings.get(as_i64(guild_id.get())).await?;

        let reset = settings.reset_lifted_bans;
        lift_ban(self.pool, guild_id, user_id, lifted_at, reset).await?;
        Ok(())
    }

    /// Bans lifted while the bot was away. Its honeypot was away too, so the newest
    /// page holds them.
    pub async fn catch_up(
        self,
        http: &Http,
        guild_id: GuildId,
    ) -> Result<(), HandlerError> {
        if !has_recent_points(self.pool, guild_id).await? {
            return Ok(());
        }

        let unban = Some(Action::Member(MemberAction::BanRemove));
        let logs =
            match guild_id.audit_logs(http, unban, None, None, None, PAGE).await {
                Ok(logs) => logs,
                // The server doesn't let the bot see its audit log.
                Err(serenity::Error::Http(e))
                    if e.status_code() == Some(StatusCode::FORBIDDEN) =>
                {
                    return Ok(());
                },
                Err(e) => return Err(e.into()),
            };

        for entry in logs.entries.iter().rev() {
            self.read(guild_id, entry).await?;
        }
        Ok(())
    }
}

/// The member whose ban was lifted, unless a honeypot did it. The reason also covers
/// another Zayden in the same server.
#[must_use]
pub fn lifted_ban(entry: &AuditLogEntry, me: UserId) -> Option<UserId> {
    let Action::Member(MemberAction::BanRemove) = entry.action else {
        return None;
    };
    if entry.user_id == Some(me) || entry.reason.as_deref() == Some(HONEYPOT_REASON)
    {
        return None;
    }
    entry.target_id.map(|target| UserId::new(target.get()))
}

/// Whether a lifted ban could change anything in this server.
pub async fn has_recent_points(
    pool: &PgPool,
    guild_id: GuildId,
) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT FROM infractions
            WHERE guild_id = $1 AND points > 0
                AND created_at > now() - INTERVAL '6 months'
        ) AS "exists!""#,
        as_i64(guild_id.get()),
    )
    .fetch_one(pool)
    .await
}

/// Safe to repeat, and an older ban never replaces a newer one.
#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because TIMESTAMPTZ has no built-in jiff mapping"
)]
pub async fn lift_ban(
    pool: &PgPool,
    guild_id: GuildId,
    user_id: UserId,
    lifted_at: Timestamp,
    reset: bool,
) -> sqlx::Result<()> {
    let points = if reset {
        0
    } else {
        points_at(pool, guild_id, user_id, Some(lifted_at))
            .await?
            .total()
            .clamp(0, BAN_POINTS)
    };

    sqlx::query!(
        "INSERT INTO lifted_bans (guild_id, user_id, lifted_at, points)
        SELECT $1, $2, $3, $4::bigint
        WHERE EXISTS (
            SELECT FROM infractions WHERE guild_id = $1 AND user_id = $2
        )
        ON CONFLICT (guild_id, user_id) DO UPDATE
        SET lifted_at = EXCLUDED.lifted_at, points = EXCLUDED.points
        WHERE lifted_bans.lifted_at < EXCLUDED.lifted_at",
        as_i64(guild_id.get()),
        as_i64(user_id.get()),
        lifted_at.to_sqlx() as jiff_sqlx::Timestamp,
        points,
    )
    .execute(pool)
    .await?;

    Ok(())
}
