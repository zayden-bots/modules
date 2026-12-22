use contracts::levels::{level_for_total, level_up_xp};
use jiff_sqlx::Timestamp;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use sqlx::prelude::FromRow;
use zayden_app::applications::Slot;
use zayden_core::{as_i64, as_u64};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageXp(i32);

impl MessageXp {
    pub const MAX: i32 = 24;
    pub const MIN: i32 = 15;

    #[must_use]
    pub fn roll() -> Self {
        Self(rand::random_range(Self::MIN..=Self::MAX))
    }

    #[must_use]
    pub const fn new(xp: i32) -> Self {
        Self(xp)
    }

    #[must_use]
    pub const fn amount(self) -> i32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelUp {
    pub from_level: i32,
    pub threshold: i32,
}

impl LevelUp {
    #[must_use]
    pub const fn check(xp: i32, level: i32) -> Option<Self> {
        let threshold = level_up_xp(level);

        if xp >= threshold {
            Some(Self { from_level: level, threshold })
        } else {
            None
        }
    }

    #[must_use]
    pub const fn new_level(self) -> i32 {
        self.from_level + 1
    }
}

pub trait LevelsRow {
    fn user_id(&self) -> UserId;

    fn xp(&self) -> i32;

    fn level(&self) -> i32;

    fn total_xp(&self) -> i64;

    fn message_count(&self) -> i64;

    fn last_xp(&self) -> jiff::Timestamp;
}

#[derive(FromRow)]
pub struct LeaderboardRow {
    pub user_id: i64,
    pub xp: i32,
    pub level: i32,
    pub total_xp: i64,
    pub message_count: i64,
}

impl LeaderboardRow {
    pub async fn guild_leaderboard(
        pool: &PgPool,
        slot: Slot,
        guild_id: GuildId,
        page: i64,
        limit: i64,
    ) -> sqlx::Result<Vec<Self>> {
        let offset = (page - 1) * 10;

        sqlx::query_as!(
            Self,
            "SELECT user_id, xp, level, total_xp, message_count FROM guild_levels
            WHERE slot = $1 AND guild_id = $2 AND total_xp > 0
            ORDER BY level DESC, xp DESC, user_id
            LIMIT $4 OFFSET $3",
            slot.as_str(),
            as_i64(guild_id.get()),
            offset,
            limit
        )
        .fetch_all(pool)
        .await
    }

    pub async fn global_leaderboard(
        pool: &PgPool,
        slot: Slot,
        page: i64,
        limit: i64,
    ) -> sqlx::Result<Vec<Self>> {
        let offset = (page - 1) * 10;

        let rows = sqlx::query!(
            r#"SELECT user_id AS "user_id!", total_xp AS "total_xp!", message_count AS "message_count!"
            FROM global_levels
            WHERE slot = $1 AND total_xp > 0
            ORDER BY total_xp DESC, user_id
            LIMIT $3 OFFSET $2"#,
            slot.as_str(),
            offset,
            limit
        )
        .fetch_all(pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| {
                let (level, xp) = global_progress(row.total_xp);
                Self {
                    user_id: row.user_id,
                    xp,
                    level,
                    total_xp: row.total_xp,
                    message_count: row.message_count,
                }
            })
            .collect())
    }
}

impl LevelsRow for LeaderboardRow {
    fn user_id(&self) -> UserId {
        UserId::new(as_u64(self.user_id))
    }

    fn xp(&self) -> i32 {
        self.xp
    }

    fn level(&self) -> i32 {
        self.level
    }

    fn total_xp(&self) -> i64 {
        self.total_xp
    }

    fn message_count(&self) -> i64 {
        self.message_count
    }

    fn last_xp(&self) -> jiff::Timestamp {
        jiff::Timestamp::UNIX_EPOCH
    }
}

/// Global level and the XP earned into it, from lifetime XP.
fn global_progress(total_xp: i64) -> (i32, i32) {
    let (level, xp) = level_for_total(total_xp);
    (level, i32::try_from(xp).unwrap_or(i32::MAX))
}

async fn global_total(
    pool: &PgPool,
    slot: Slot,
    id: UserId,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar!(
        r#"SELECT total_xp AS "total_xp!" FROM global_levels WHERE slot = $1 AND user_id = $2"#,
        slot.as_str(),
        as_i64(id.get())
    )
    .fetch_optional(pool)
    .await
}

#[derive(FromRow)]
pub struct RankRow {
    pub xp: i32,
    pub level: i32,
}

impl RankRow {
    pub async fn get(
        pool: &PgPool,
        slot: Slot,
        id: UserId,
    ) -> sqlx::Result<Option<Self>> {
        let total = global_total(pool, slot, id).await?;

        Ok(total.map(|total| {
            let (level, xp) = global_progress(total);
            Self { xp, level }
        }))
    }

    pub async fn user_rank(
        pool: &PgPool,
        slot: Slot,
        user_id: UserId,
    ) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar!(
            r#"SELECT rank AS "rank!" FROM (
                SELECT user_id, ROW_NUMBER() OVER (ORDER BY total_xp DESC, user_id) AS rank
                FROM global_levels
                WHERE slot = $1 AND total_xp > 0
            ) AS ranked
            WHERE user_id = $2"#,
            slot.as_str(),
            as_i64(user_id.get())
        )
        .fetch_optional(pool)
        .await
    }

    pub async fn guild_get(
        pool: &PgPool,
        slot: Slot,
        guild_id: GuildId,
        id: UserId,
    ) -> sqlx::Result<Option<Self>> {
        sqlx::query_as!(
            Self,
            "SELECT xp, level FROM guild_levels WHERE slot = $1 AND guild_id = $2 AND user_id = $3",
            slot.as_str(),
            as_i64(guild_id.get()),
            as_i64(id.get())
        )
        .fetch_optional(pool)
        .await
    }

    pub async fn guild_user_rank(
        pool: &PgPool,
        slot: Slot,
        guild_id: GuildId,
        user_id: UserId,
    ) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar!(
            r#"SELECT rank AS "rank!" FROM (
                SELECT user_id, ROW_NUMBER() OVER (ORDER BY level DESC, xp DESC, user_id) AS rank
                FROM guild_levels
                WHERE slot = $1 AND guild_id = $2 AND total_xp > 0
            ) AS ranked
            WHERE user_id = $3"#,
            slot.as_str(),
            as_i64(guild_id.get()),
            as_i64(user_id.get())
        )
        .fetch_optional(pool)
        .await
    }
}

impl Default for RankRow {
    fn default() -> Self {
        Self { xp: 0, level: 1 }
    }
}

impl LevelsRow for RankRow {
    fn user_id(&self) -> UserId {
        UserId::default()
    }

    fn xp(&self) -> i32 {
        self.xp
    }

    fn level(&self) -> i32 {
        self.level
    }

    fn total_xp(&self) -> i64 {
        0
    }

    fn message_count(&self) -> i64 {
        0
    }

    fn last_xp(&self) -> jiff::Timestamp {
        jiff::Timestamp::UNIX_EPOCH
    }
}

#[derive(FromRow)]
pub struct XpRow {
    pub xp: i32,
    pub level: i32,
    pub total_xp: i64,
}

impl XpRow {
    pub async fn get(
        pool: &PgPool,
        slot: Slot,
        id: UserId,
    ) -> sqlx::Result<Option<Self>> {
        let total = global_total(pool, slot, id).await?;

        Ok(total.map(|total_xp| {
            let (level, xp) = global_progress(total_xp);
            Self { xp, level, total_xp }
        }))
    }

    pub async fn guild_get(
        pool: &PgPool,
        slot: Slot,
        guild_id: GuildId,
        id: UserId,
    ) -> sqlx::Result<Option<Self>> {
        sqlx::query_as!(
            Self,
            "SELECT xp, level, total_xp FROM guild_levels WHERE slot = $1 AND guild_id = $2 AND user_id = $3",
            slot.as_str(),
            as_i64(guild_id.get()),
            as_i64(id.get())
        )
        .fetch_optional(pool)
        .await
    }
}

impl Default for XpRow {
    fn default() -> Self {
        Self { xp: 0, level: 1, total_xp: 0 }
    }
}

impl LevelsRow for XpRow {
    fn user_id(&self) -> UserId {
        UserId::default()
    }

    fn xp(&self) -> i32 {
        self.xp
    }

    fn level(&self) -> i32 {
        self.level
    }

    fn total_xp(&self) -> i64 {
        self.total_xp
    }

    fn message_count(&self) -> i64 {
        0
    }

    fn last_xp(&self) -> jiff::Timestamp {
        jiff::Timestamp::UNIX_EPOCH
    }
}

#[derive(FromRow)]
pub struct GuildLevelRow {
    pub guild_id: i64,
    pub user_id: i64,
    pub xp: i32,
    pub level: i32,
    pub total_xp: i64,
    pub message_count: i64,
    pub last_xp: Timestamp,
}

impl GuildLevelRow {
    pub async fn get(
        pool: &PgPool,
        slot: Slot,
        guild_id: GuildId,
        id: UserId,
    ) -> sqlx::Result<Option<Self>> {
        sqlx::query_as!(
            Self,
            r#"SELECT guild_id, user_id, xp, level, total_xp, message_count, last_xp as "last_xp: jiff_sqlx::Timestamp" FROM guild_levels WHERE slot = $1 AND guild_id = $2 AND user_id = $3"#,
            slot.as_str(),
            as_i64(guild_id.get()),
            as_i64(id.get())
        )
        .fetch_optional(pool)
        .await
    }
}

impl LevelsRow for GuildLevelRow {
    fn user_id(&self) -> UserId {
        UserId::new(as_u64(self.user_id))
    }

    fn xp(&self) -> i32 {
        self.xp
    }

    fn level(&self) -> i32 {
        self.level
    }

    fn total_xp(&self) -> i64 {
        self.total_xp
    }

    fn message_count(&self) -> i64 {
        self.message_count
    }

    fn last_xp(&self) -> jiff::Timestamp {
        self.last_xp.to_jiff()
    }
}
