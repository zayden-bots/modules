use async_trait::async_trait;
use contracts::{ContractError, StatChange, StatInfo, StatRef, StatSource};
use serenity::all::{GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, as_i64, as_u64};

use crate::error::Result;

const COUNTS: &str = "counting.counts";

static STATS: [StatInfo; 1] = [StatInfo {
    key: COUNTS,
    label: "Counts",
    prefix: "",
    suffix: " counts",
    flag: false,
}];

/// Correct counts over a server's counting channels.
pub struct CountingStats;

#[async_trait]
impl StatSource for CountingStats {
    fn stats(&self) -> &'static [StatInfo] {
        &STATS
    }

    async fn value(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        user: UserId,
    ) -> Result<i64, ContractError> {
        if of.stat != COUNTS {
            return Ok(0);
        }
        let value = sqlx::query_scalar!(
            r#"SELECT COALESCE(SUM(s.correct), 0)::bigint AS "value!"
            FROM counting_user_stats s
            JOIN counting_channels c ON c.channel_id = s.channel_id
            WHERE s.guild_id = $1 AND c.slot = $2 AND s.user_id = $3"#,
            as_i64(of.guild.get()),
            of.slot.as_str(),
            as_i64(user.get())
        )
        .fetch_one(conn)
        .await?;
        Ok(value)
    }

    async fn at_least(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        min: i64,
        after: i64,
        limit: i64,
    ) -> Result<Vec<(UserId, i64)>, ContractError> {
        if of.stat != COUNTS {
            return Ok(Vec::new());
        }
        let rows = sqlx::query!(
            r#"SELECT s.user_id, SUM(s.correct)::bigint AS "value!"
            FROM counting_user_stats s
            JOIN counting_channels c ON c.channel_id = s.channel_id
            WHERE s.guild_id = $1 AND c.slot = $2 AND s.user_id > $3
            GROUP BY s.user_id HAVING SUM(s.correct) >= $4::bigint
            ORDER BY s.user_id
            LIMIT $5"#,
            as_i64(of.guild.get()),
            of.slot.as_str(),
            after,
            min,
            limit
        )
        .fetch_all(conn)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| (UserId::new(as_u64(row.user_id)), row.value))
            .collect())
    }
}

/// Sends a member's count total to the stat listeners, when any of them asks for it.
pub async fn notify_counts(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    guild: GuildId,
    user: UserId,
) -> Result<()> {
    if !contracts::stats::watched(caps, slot, guild, COUNTS).await {
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    // Rows stay locked until the listeners are done, so a later call reads a newer
    // total.
    let value = sqlx::query_scalar!(
        r#"SELECT COALESCE(SUM(correct), 0)::bigint AS "value!"
        FROM (
            SELECT s.correct
            FROM counting_user_stats s
            JOIN counting_channels c ON c.channel_id = s.channel_id
            WHERE s.guild_id = $1 AND c.slot = $2 AND s.user_id = $3
            ORDER BY s.channel_id
            FOR UPDATE OF s
        ) AS locked"#,
        as_i64(guild.get()),
        slot.as_str(),
        as_i64(user.get())
    )
    .fetch_one(&mut *tx)
    .await?;
    let change = StatChange { slot, guild, user, stat: COUNTS.to_owned(), value };
    contracts::stats::notify(&mut tx, caps, slot, guild, &[change]).await?;
    tx.commit().await?;
    Ok(())
}

pub(crate) struct Standing {
    pub counts: i64,
    pub rank: i64,
}

/// A member's counts in one server, ranked in the order of the server board.
pub(crate) async fn standing(
    pool: &PgPool,
    slot: Slot,
    guild_id: i64,
    user_id: i64,
) -> Result<Option<Standing>, sqlx::Error> {
    sqlx::query_as!(
        Standing,
        r#"SELECT counts AS "counts!", rank AS "rank!" FROM (
            SELECT s.user_id, SUM(s.correct)::bigint AS counts,
                ROW_NUMBER() OVER (ORDER BY SUM(s.correct) DESC, s.user_id) AS rank
            FROM counting_user_stats s
            JOIN counting_channels c ON c.channel_id = s.channel_id
            WHERE s.guild_id = $1 AND c.slot = $2
            GROUP BY s.user_id HAVING SUM(s.correct) > 0
        ) AS ranks WHERE user_id = $3"#,
        guild_id,
        slot.as_str(),
        user_id
    )
    .fetch_optional(pool)
    .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UserSummary {
    pub correct: i64,
    pub wrong: i64,
    pub saves_used: i64,
    pub best_streak: i64,
    pub channels: i64,
    pub last_count_secs: Option<i64>,
}

pub async fn user_summary(
    pool: &PgPool,
    guild_id: i64,
    user_id: i64,
) -> Result<UserSummary> {
    let row = sqlx::query!(
        r#"SELECT
            COALESCE(SUM(correct), 0)::bigint AS "correct!",
            COALESCE(SUM(wrong), 0)::bigint AS "wrong!",
            COALESCE(SUM(saves_used), 0)::bigint AS "saves_used!",
            COALESCE(MAX(best_streak), 0)::bigint AS "best_streak!",
            COUNT(*) AS "channels!",
            EXTRACT(EPOCH FROM MAX(last_count_at))::bigint AS "last_count_secs?"
        FROM counting_user_stats WHERE guild_id = $1 AND user_id = $2"#,
        guild_id,
        user_id
    )
    .fetch_one(pool)
    .await?;
    Ok(UserSummary {
        correct: row.correct,
        wrong: row.wrong,
        saves_used: row.saves_used,
        best_streak: row.best_streak,
        channels: row.channels,
        last_count_secs: row.last_count_secs,
    })
}
