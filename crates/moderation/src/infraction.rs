use std::fmt::Display;

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx;
use serenity::all::{Colour, GuildId, Permissions, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Source;
use zayden_app::parents::{ensure_guild, ensure_user};
use zayden_core::as_i64;
use zayden_core::fragment::missing_permissions;
use zayden_core::mod_log::{self, Entry};
use zayden_core::paginate::Window;

use crate::ModerationError;

pub const NO_REASON: &str = "No reason provided.";
/// The width of `infractions.reason`, in characters.
pub const REASON_MAX_CHARS: u16 = 255;
/// Recent points that end in a ban.
pub const BAN_POINTS: i64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "infraction_kind")]
pub enum InfractionKind {
    Warn,
    Mute,
    Kick,
    SoftBan,
    Ban,
}

impl Display for InfractionKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Warn => "Warn",
            Self::Mute => "Mute",
            Self::Kick => "Kick",
            Self::SoftBan => "SoftBan",
            Self::Ban => "Ban",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecentPoints {
    /// What is left from before a lifted ban.
    pub kept: i64,
    pub given: i64,
}

impl RecentPoints {
    #[must_use]
    pub const fn total(self) -> i64 {
        self.kept.saturating_add(self.given)
    }
}

pub fn next_step(
    recent: RecentPoints,
    points: i32,
    permissions: Option<Permissions>,
) -> Result<i64, ModerationError> {
    let given = recent.given.saturating_add(i64::from(points));
    let step = recent.kept.saturating_add(given).clamp(1, BAN_POINTS);
    let may_ban =
        missing_permissions(Permissions::BAN_MEMBERS, None, permissions).is_empty();

    if step < BAN_POINTS || may_ban {
        Ok(step)
    } else if given < BAN_POINTS {
        Ok(BAN_POINTS - 1)
    } else {
        Err(ModerationError::CannotBan)
    }
}

pub struct NewInfraction<'a> {
    pub guild_id: GuildId,
    pub target_id: UserId,
    pub target_username: &'a str,
    pub kind: InfractionKind,
    pub moderator_id: UserId,
    pub moderator_username: &'a str,
    pub points: i32,
    pub reason: &'a str,
    pub slot: Slot,
    pub source: Source,
    pub lasts: Option<SignedDuration>,
    pub note: Option<&'a str>,
}

impl NewInfraction<'_> {
    pub async fn record(&self, pool: &PgPool) -> sqlx::Result<()> {
        let guild_id = as_i64(self.guild_id.get());
        let target_id = as_i64(self.target_id.get());
        let moderator_id = as_i64(self.moderator_id.get());

        let mut tx = pool.begin().await?;

        ensure_guild(&mut *tx, guild_id).await?;

        ensure_user(&mut *tx, target_id, self.target_username).await?;

        ensure_user(&mut *tx, moderator_id, self.moderator_username).await?;

        let id = sqlx::query_scalar!(
            "INSERT INTO infractions
                (user_id, username, guild_id, infraction_type,
                 moderator_id, moderator_username, points, reason)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING id",
            target_id,
            self.target_username,
            guild_id,
            self.kind as _,
            moderator_id,
            self.moderator_username,
            self.points,
            self.reason,
        )
        .fetch_one(&mut *tx)
        .await?;

        let post = self.entry().post();
        let key = id.to_string();
        mod_log::write(&mut tx, guild_id, self.slot, self.source, &key, post)
            .await?;

        tx.commit().await?;

        Ok(())
    }

    #[must_use]
    pub fn entry(&self) -> Entry {
        let (title, colour) = match self.kind {
            InfractionKind::Warn => ("Member warned", Colour::GOLD),
            InfractionKind::Mute => ("Member muted", Colour::ORANGE),
            InfractionKind::Kick => ("Member kicked", Colour::ORANGE),
            InfractionKind::SoftBan => ("Member softbanned", Colour::RED),
            InfractionKind::Ban => ("Member banned", Colour::DARK_RED),
        };
        let mut entry = Entry::new(title)
            .colour(colour)
            .named("Member", as_i64(self.target_id.get()), self.target_username)
            .member("Moderator", as_i64(self.moderator_id.get()))
            .line("Points", self.points.to_string());
        if let Some(lasts) = self.lasts {
            entry = entry.line("Lasts", format_duration(lasts));
        }
        if let Some(note) = self.note {
            entry = entry.line("Note", note);
        }
        entry.quote(self.reason)
    }
}

pub(crate) fn format_duration(duration: SignedDuration) -> String {
    const HOUR: i64 = 60 * 60;
    const DAY: i64 = 24 * HOUR;

    let secs = duration.as_secs();

    let days = secs / DAY;
    if days > 0 {
        return format!("{days} day{}", if days > 1 { "s" } else { "" });
    }

    let hours = secs / HOUR;
    format!("{hours} hour{}", if hours > 1 { "s" } else { "" })
}

pub struct InfractionRow {
    pub id: i32,
    pub user_id: i64,
    pub username: String,
    pub infraction_type: InfractionKind,
    pub moderator_id: i64,
    pub moderator_username: String,
    pub points: i32,
    pub reason: String,
}

impl InfractionRow {
    /// Newest first, and whether there are more rows after this window.
    pub async fn page(
        pool: &PgPool,
        guild_id: GuildId,
        user_id: UserId,
        recent: bool,
        window: Window,
    ) -> sqlx::Result<(Vec<Self>, bool)> {
        let rows = sqlx::query_as!(
            InfractionRow,
            r#"SELECT
                id,
                user_id,
                username,
                infraction_type AS "infraction_type: InfractionKind",
                moderator_id,
                moderator_username,
                points,
                reason
            FROM infractions
            WHERE user_id = $1 AND guild_id = $2
                AND (NOT $3::bool OR created_at > now() - INTERVAL '6 months')
            ORDER BY id DESC
            LIMIT $4 OFFSET $5"#,
            as_i64(user_id.get()),
            as_i64(guild_id.get()),
            recent,
            window.fetch_limit(),
            window.offset(),
        )
        .fetch_all(pool)
        .await?;

        Ok(window.split(rows))
    }
}

pub async fn recent_points(
    pool: &PgPool,
    guild_id: GuildId,
    user_id: UserId,
) -> sqlx::Result<RecentPoints> {
    points_at(pool, guild_id, user_id, None).await
}

/// `at` is now when it is `None`. Points kept from before a lifted ban drop by 1 a
/// day until the next infraction.
#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because TIMESTAMPTZ has no built-in jiff mapping"
)]
pub(crate) async fn points_at(
    pool: &PgPool,
    guild_id: GuildId,
    user_id: UserId,
    at: Option<Timestamp>,
) -> sqlx::Result<RecentPoints> {
    sqlx::query_as!(
        RecentPoints,
        r#"WITH span AS (
            SELECT until, until - INTERVAL '6 months' AS since
            FROM (SELECT COALESCE($3, now()) AS until) AS moment
        ), lift AS (
            SELECT lifted_at, points
            FROM lifted_bans, span
            WHERE user_id = $1 AND guild_id = $2
                AND lifted_at > since AND lifted_at <= until
        ), later AS (
            SELECT points, created_at
            FROM infractions, span
            WHERE user_id = $1 AND guild_id = $2
                AND created_at > since AND created_at <= until
                AND created_at > ALL (SELECT lifted_at FROM lift)
        )
        SELECT
            COALESCE((SELECT SUM(points) FROM later), 0) AS "given!",
            COALESCE((
                SELECT GREATEST(0, points - FLOOR(EXTRACT(
                    epoch FROM COALESCE(
                        (SELECT MIN(created_at) FROM later), until
                    ) - lifted_at
                ) / 86400))::bigint
                FROM lift, span
            ), 0) AS "kept!""#,
        as_i64(user_id.get()),
        as_i64(guild_id.get()),
        at.map(ToSqlx::to_sqlx) as Option<jiff_sqlx::Timestamp>,
    )
    .fetch_one(pool)
    .await
}
