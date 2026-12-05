use sqlx::PgPool;

use crate::engine::{
    self,
    CountState,
    FailReason,
    Judgement,
    PERSONAL_CAP_QUARTERS,
    QUARTERS_PER_SAVE,
    Rules,
    SaveSource,
};
use crate::error::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailRole {
    pub role_id: i64,
    pub secs: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Counted {
        value: i64,
        idx: i64,
        next: i64,
        new_record: bool,
    },
    Saved {
        source: SaveSource,
        reason: FailReason,
        quarters_left: i32,
        next: i64,
    },
    Failed {
        reason: FailReason,
        reached: i64,
        best: i64,
        restart: i64,
        fail_role: Option<FailRole>,
    },
    WrongStart {
        expected: i64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    pub verdict: Verdict,
    pub earned_quarter: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelRow {
    pub channel_id: i64,
    pub guild_id: i64,
    pub state: CountState,
    pub rules: Rules,
    pub last_message_id: Option<i64>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastCount {
    pub message_id: i64,
    pub user_id: i64,
    pub value: i64,
    pub next: i64,
}

struct RawChannel {
    channel_id: i64,
    guild_id: i64,
    idx: i64,
    current: i64,
    best: i64,
    fails: i64,
    recent_user_ids: Vec<i64>,
    record_run: bool,
    start: i64,
    step: i64,
    consecutive: i16,
    last_message_id: Option<i64>,
    enabled: bool,
}

impl From<RawChannel> for ChannelRow {
    fn from(row: RawChannel) -> Self {
        Self {
            channel_id: row.channel_id,
            guild_id: row.guild_id,
            state: CountState {
                idx: row.idx,
                current: row.current,
                best: row.best,
                fails: row.fails,
                recent: row.recent_user_ids,
                record_run: row.record_run,
            },
            rules: Rules {
                start: row.start,
                step: row.step,
                consecutive: u8::try_from(row.consecutive).unwrap_or(1),
            },
            last_message_id: row.last_message_id,
            enabled: row.enabled,
        }
    }
}

fn next_of(state: &CountState, rules: Rules) -> i64 {
    engine::expected(state, rules).unwrap_or(i64::MAX)
}

const fn reason_text(reason: FailReason) -> &'static str {
    match reason {
        FailReason::WrongNumber { .. } => "wrong_number",
        FailReason::DoubleCount => "double_count",
    }
}

pub async fn apply(
    pool: &PgPool,
    channel_id: i64,
    user_id: i64,
    message_id: i64,
    value: i64,
) -> Result<Option<Applied>> {
    let mut tx = pool.begin().await?;
    let Some(row) = sqlx::query!(
        "SELECT guild_id, idx, current, best, fails, recent_user_ids, start, step, consecutive, fail_role_id, fail_role_secs,
            (best_at IS NOT NULL AND best_at >= run_started_at) AS \"record_run!\"
        FROM counting_channels WHERE channel_id = $1 AND enabled FOR UPDATE",
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(None);
    };

    let guild_id = row.guild_id;
    let rules = Rules {
        start: row.start,
        step: row.step,
        consecutive: u8::try_from(row.consecutive).unwrap_or(1),
    };
    let state = CountState {
        idx: row.idx,
        current: row.current,
        best: row.best,
        fails: row.fails,
        recent: row.recent_user_ids,
        record_run: row.record_run,
    };

    let mut earned_quarter = false;
    let verdict = match engine::judge(&state, rules, user_id, value) {
        Judgement::Correct { next, new_record } => {
            sqlx::query!(
                "UPDATE counting_channels SET idx = $2, current = $3, best = $4,
                    best_at = CASE WHEN $4 > best THEN clock_timestamp() ELSE best_at END,
                    recent_user_ids = $5, last_message_id = $6
                WHERE channel_id = $1",
                channel_id,
                next.idx,
                next.current,
                next.best,
                &next.recent,
                message_id
            )
            .execute(&mut *tx)
            .await?;
            sqlx::query!(
                "INSERT INTO counting_user_stats (channel_id, user_id, guild_id, correct, streak, best_streak, last_count_at)
                VALUES ($1, $2, $3, 1, 1, 1, now())
                ON CONFLICT (channel_id, user_id) DO UPDATE SET
                    correct = counting_user_stats.correct + 1,
                    streak = counting_user_stats.streak + 1,
                    best_streak = GREATEST(counting_user_stats.best_streak, counting_user_stats.streak + 1),
                    last_count_at = now()",
                channel_id,
                user_id,
                guild_id
            )
            .execute(&mut *tx)
            .await?;
            sqlx::query!(
                "INSERT INTO counting_monthly (channel_id, month, user_id, guild_id, correct)
                VALUES ($1, date_trunc('month', now() AT TIME ZONE 'UTC')::date, $2, $3, 1)
                ON CONFLICT (channel_id, month, user_id) DO UPDATE SET
                    correct = counting_monthly.correct + 1",
                channel_id,
                user_id,
                guild_id
            )
            .execute(&mut *tx)
            .await?;
            let earned = sqlx::query_scalar!(
                "INSERT INTO counting_user_saves (user_id, quarters, last_earned)
                VALUES ($1, 1, (now() AT TIME ZONE 'UTC')::date)
                ON CONFLICT (user_id) DO UPDATE SET
                    quarters = LEAST(counting_user_saves.quarters + 1, $2),
                    last_earned = EXCLUDED.last_earned
                WHERE counting_user_saves.last_earned IS DISTINCT FROM EXCLUDED.last_earned
                    AND counting_user_saves.quarters < $2
                RETURNING quarters",
                user_id,
                PERSONAL_CAP_QUARTERS
            )
            .fetch_optional(&mut *tx)
            .await?;
            earned_quarter = earned.is_some();
            Verdict::Counted {
                value,
                idx: next.idx,
                next: next_of(&next, rules),
                new_record,
            }
        },
        Judgement::Wrong(reason) => {
            let personal = sqlx::query_scalar!(
                "SELECT quarters FROM counting_user_saves WHERE user_id = $1 FOR UPDATE",
                user_id
            )
            .fetch_optional(&mut *tx)
            .await?
            .unwrap_or(0);
            let prior = sqlx::query!(
                r#"SELECT correct,
                    (last_guild_save_at IS NOT NULL AND last_guild_save_at >=
                        (SELECT run_started_at FROM counting_channels WHERE channel_id = $1)) AS "saved_this_run!"
                FROM counting_user_stats WHERE channel_id = $1 AND user_id = $2"#,
                channel_id,
                user_id
            )
            .fetch_optional(&mut *tx)
            .await?;
            let guild_allowed = matches!(reason, FailReason::WrongNumber { .. })
                && prior
                    .is_some_and(|prior| prior.correct > 0 && !prior.saved_this_run);
            let guild = if guild_allowed {
                sqlx::query_scalar!(
                    "SELECT quarters FROM counting_guild_saves WHERE guild_id = $1 FOR UPDATE",
                    guild_id
                )
                .fetch_optional(&mut *tx)
                .await?
                .unwrap_or(0)
            } else {
                0
            };

            if let Some(source) = engine::pick_save(personal, guild, guild_allowed) {
                let quarters_left = match source {
                    SaveSource::Personal => {
                        sqlx::query_scalar!(
                            "UPDATE counting_user_saves SET quarters = quarters - $2
                            WHERE user_id = $1 RETURNING quarters",
                            user_id,
                            QUARTERS_PER_SAVE
                        )
                        .fetch_one(&mut *tx)
                        .await?
                    },
                    SaveSource::Guild => {
                        sqlx::query_scalar!(
                            "UPDATE counting_guild_saves SET quarters = quarters - $2
                            WHERE guild_id = $1 RETURNING quarters",
                            guild_id,
                            QUARTERS_PER_SAVE
                        )
                        .fetch_one(&mut *tx)
                        .await?
                    },
                };
                sqlx::query!(
                    "INSERT INTO counting_user_stats (channel_id, user_id, guild_id, wrong, saves_used, streak, last_guild_save_at)
                    VALUES ($1, $2, $3, 1, 1, 0, CASE WHEN $4 THEN clock_timestamp() END)
                    ON CONFLICT (channel_id, user_id) DO UPDATE SET
                        wrong = counting_user_stats.wrong + 1,
                        saves_used = counting_user_stats.saves_used + 1,
                        streak = 0,
                        last_guild_save_at = CASE WHEN $4 THEN clock_timestamp()
                            ELSE counting_user_stats.last_guild_save_at END",
                    channel_id,
                    user_id,
                    guild_id,
                    matches!(source, SaveSource::Guild)
                )
                .execute(&mut *tx)
                .await?;
                Verdict::Saved {
                    source,
                    reason,
                    quarters_left,
                    next: next_of(&state, rules),
                }
            } else {
                let after = engine::after_fail(&state);
                sqlx::query!(
                    "INSERT INTO counting_runs (channel_id, guild_id, started_at, ended_at, reached, last_value, ruined_by, reason)
                    SELECT channel_id, guild_id, run_started_at, clock_timestamp(), $2, $3, $4, $5
                    FROM counting_channels WHERE channel_id = $1",
                    channel_id,
                    state.idx,
                    state.current,
                    user_id,
                    reason_text(reason)
                )
                .execute(&mut *tx)
                .await?;
                sqlx::query!(
                    "UPDATE counting_channels SET idx = 0, current = 0, recent_user_ids = '{}',
                        last_message_id = NULL, fails = $2, run_started_at = clock_timestamp()
                    WHERE channel_id = $1",
                    channel_id,
                    after.fails
                )
                .execute(&mut *tx)
                .await?;
                sqlx::query!(
                    "INSERT INTO counting_user_stats (channel_id, user_id, guild_id, wrong, streak)
                    VALUES ($1, $2, $3, 1, 0)
                    ON CONFLICT (channel_id, user_id) DO UPDATE SET
                        wrong = counting_user_stats.wrong + 1,
                        streak = 0",
                    channel_id,
                    user_id,
                    guild_id
                )
                .execute(&mut *tx)
                .await?;
                Verdict::Failed {
                    reason,
                    reached: state.idx,
                    best: state.best,
                    restart: rules.start,
                    fail_role: row.fail_role_id.map(|role_id| FailRole {
                        role_id,
                        secs: row.fail_role_secs,
                    }),
                }
            }
        },
        Judgement::WrongStart { expected } => Verdict::WrongStart { expected },
    };

    tx.commit().await?;
    Ok(Some(Applied { verdict, earned_quarter }))
}

pub async fn channel(pool: &PgPool, channel_id: i64) -> Result<Option<ChannelRow>> {
    let row = sqlx::query_as!(
        RawChannel,
        "SELECT channel_id, guild_id, idx, current, best, fails, recent_user_ids, start, step, consecutive, last_message_id, enabled,
            (best_at IS NOT NULL AND best_at >= run_started_at) AS \"record_run!\"
        FROM counting_channels WHERE channel_id = $1",
        channel_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(ChannelRow::from))
}

pub async fn guild_channels(
    pool: &PgPool,
    guild_id: i64,
) -> Result<Vec<ChannelRow>> {
    let rows = sqlx::query_as!(
        RawChannel,
        "SELECT channel_id, guild_id, idx, current, best, fails, recent_user_ids, start, step, consecutive, last_message_id, enabled,
            (best_at IS NOT NULL AND best_at >= run_started_at) AS \"record_run!\"
        FROM counting_channels WHERE guild_id = $1 AND enabled
        ORDER BY created_at, channel_id",
        guild_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(ChannelRow::from).collect())
}

pub async fn last_count(
    pool: &PgPool,
    channel_id: i64,
) -> Result<Option<LastCount>> {
    let Some(row) = channel(pool, channel_id).await?.filter(|row| row.enabled)
    else {
        return Ok(None);
    };
    let (Some(message_id), Some(&user_id)) =
        (row.last_message_id, row.state.recent.first())
    else {
        return Ok(None);
    };
    if row.state.idx <= 0 {
        return Ok(None);
    }
    Ok(Some(LastCount {
        message_id,
        user_id,
        value: row.state.current,
        next: next_of(&row.state, row.rules),
    }))
}
