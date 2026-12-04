use sqlx::PgPool;

use crate::error::Result;
use crate::scores;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CountState {
    pub current: i64,
    pub best: i64,
    pub last_user_id: Option<i64>,
    pub fails: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetReason {
    WrongNumber { expected: i64 },
    DoubleCount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Counted { next: CountState },
    Reset { next: CountState, reached: i64, reason: ResetReason },
    WrongStart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountingRow {
    pub channel_id: Option<i64>,
    pub state: CountState,
}

#[must_use]
pub fn parse_count(content: &str) -> Option<i64> {
    let trimmed = content.trim();
    let valid = (1..=18).contains(&trimmed.len())
        && trimmed.bytes().all(|b| b.is_ascii_digit())
        && !trimmed.starts_with('0');
    if valid { trimmed.parse().ok() } else { None }
}

const fn reset(state: CountState) -> CountState {
    CountState {
        current: 0,
        best: state.best,
        last_user_id: None,
        fails: state.fails.saturating_add(1),
    }
}

#[must_use]
pub fn judge(state: CountState, user_id: i64, n: i64) -> Verdict {
    if state.current > 0 && state.last_user_id == Some(user_id) {
        return Verdict::Reset {
            next: reset(state),
            reached: state.current,
            reason: ResetReason::DoubleCount,
        };
    }
    if n == state.current.saturating_add(1) {
        return Verdict::Counted {
            next: CountState {
                current: n,
                best: state.best.max(n),
                last_user_id: Some(user_id),
                fails: state.fails,
            },
        };
    }
    if state.current == 0 {
        return Verdict::WrongStart;
    }
    Verdict::Reset {
        next: reset(state),
        reached: state.current,
        reason: ResetReason::WrongNumber {
            expected: state.current.saturating_add(1),
        },
    }
}

pub async fn apply(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    user_id: i64,
    n: i64,
) -> Result<Option<Verdict>> {
    let mut tx = pool.begin().await?;
    let row = sqlx::query!(
        "SELECT channel_id, current, best, last_user_id, fails
        FROM arcade_counting WHERE guild_id = $1 FOR UPDATE",
        guild_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row.filter(|row| row.channel_id == Some(channel_id)) else {
        return Ok(None);
    };

    let state = CountState {
        current: row.current,
        best: row.best,
        last_user_id: row.last_user_id,
        fails: row.fails,
    };
    let verdict = judge(state, user_id, n);
    if let Verdict::Counted { next } | Verdict::Reset { next, .. } = verdict {
        sqlx::query!(
            "UPDATE arcade_counting
            SET current = $2, best = $3, last_user_id = $4, fails = $5
            WHERE guild_id = $1",
            guild_id,
            next.current,
            next.best,
            next.last_user_id,
            next.fails
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Some(verdict))
}

pub async fn set_channel(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<()> {
    scores::ensure_guild(pool, guild_id).await?;
    sqlx::query!(
        "INSERT INTO arcade_counting (guild_id, channel_id) VALUES ($1, $2)
        ON CONFLICT (guild_id) DO UPDATE SET
            channel_id = EXCLUDED.channel_id,
            current = CASE WHEN arcade_counting.channel_id IS DISTINCT FROM EXCLUDED.channel_id
                           THEN 0 ELSE arcade_counting.current END,
            last_user_id = CASE WHEN arcade_counting.channel_id IS DISTINCT FROM EXCLUDED.channel_id
                                THEN NULL ELSE arcade_counting.last_user_id END",
        guild_id,
        channel_id
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn disable(pool: &PgPool, guild_id: i64) -> Result<()> {
    sqlx::query!(
        "UPDATE arcade_counting
        SET channel_id = NULL, current = 0, last_user_id = NULL
        WHERE guild_id = $1",
        guild_id
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get(pool: &PgPool, guild_id: i64) -> Result<Option<CountingRow>> {
    let row = sqlx::query!(
        "SELECT channel_id, current, best, last_user_id, fails
        FROM arcade_counting WHERE guild_id = $1",
        guild_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| CountingRow {
        channel_id: row.channel_id,
        state: CountState {
            current: row.current,
            best: row.best,
            last_user_id: row.last_user_id,
            fails: row.fails,
        },
    }))
}
