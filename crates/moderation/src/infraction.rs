use std::fmt::Display;

use serenity::all::{GuildId, Permissions, UserId};
use sqlx::PgPool;
use zayden_app::parents::{ensure_guild, ensure_user};
use zayden_core::as_i64;
use zayden_core::fragment::missing_permissions;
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

/// Whether this many recent points may be given; the most severe step is a ban.
pub fn check_may_punish(
    points: i64,
    permissions: Option<Permissions>,
) -> Result<(), ModerationError> {
    let needed = if points < BAN_POINTS {
        Permissions::empty()
    } else {
        Permissions::BAN_MEMBERS
    };
    if missing_permissions(needed, None, permissions).is_empty() {
        Ok(())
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

        sqlx::query!(
            "INSERT INTO infractions
                (user_id, username, guild_id, infraction_type,
                 moderator_id, moderator_username, points, reason)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            target_id,
            self.target_username,
            guild_id,
            self.kind as _,
            moderator_id,
            self.moderator_username,
            self.points,
            self.reason,
        )
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(())
    }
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
) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT COALESCE(SUM(points), 0) AS "points!"
        FROM infractions
        WHERE user_id = $1 AND guild_id = $2
            AND created_at > now() - INTERVAL '6 months'"#,
        as_i64(user_id.get()),
        as_i64(guild_id.get()),
    )
    .fetch_one(pool)
    .await
}
