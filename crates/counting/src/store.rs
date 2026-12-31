use std::slice;

use contracts::{Bump, activity};
use serenity::all::{GenericChannelId, GuildId, MessageId, UserId};
use sqlx::{PgPool, Postgres, Transaction};
use zayden_app::applications::Slot;
use zayden_app::config::{Shown, changes};
use zayden_app::ledger;
use zayden_app::mod_log::Editor;
use zayden_core::as_u64;

use crate::activity::{CountMessage, counted};
use crate::engine::{
    self,
    CountState,
    FailReason,
    Judgement,
    PERSONAL_CAP_QUARTERS,
    QUARTERS_PER_SAVE,
    Rules,
    SaveSource,
    Turn,
};
use crate::error::{CountingError, Result};
use crate::projection::{COUNTS, RANKED};
use crate::saves;
use crate::sequence::Sequence;
use crate::settings::area;
use crate::system::NumberSystem;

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
        user_correct: i64,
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
        last_value: i64,
        best: i64,
        restart: i64,
        checkpoint: bool,
        fail_role: Option<FailRole>,
        ruined_by_recent: i64,
        timeout: Option<FailRole>,
    },
    WrongStart {
        expected: i64,
    },
    Cooldown {
        remaining_secs: i64,
    },
    Ignored,
    Completed {
        value: i64,
        reached: i64,
        restart: i64,
        new_record: bool,
        user_correct: i64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Submission {
    pub user_id: i64,
    pub message_id: i64,
    pub value: i64,
    pub alt: Option<i64>,
    pub lenient: bool,
    pub system: NumberSystem,
    pub pro: bool,
    /// A bot's count moves the totals but rewards nothing.
    pub bot: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    pub verdict: Verdict,
    pub earned_quarter: bool,
    pub system: NumberSystem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelRow {
    pub channel_id: i64,
    pub guild_id: i64,
    pub state: CountState,
    pub rules: Rules,
    pub system: NumberSystem,
    pub last_message_id: Option<i64>,
    pub enabled: bool,
    pub run_solo: bool,
    pub run_no_fail: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastCount {
    pub message_id: i64,
    pub user_id: i64,
    pub value: i64,
    pub next: i64,
    pub system: NumberSystem,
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
    system: String,
    sequence: String,
    start: i64,
    step: i64,
    consecutive: i16,
    fail_action: String,
    checkpoint_every: i64,
    cooldown_secs: i32,
    checkpoint_idx: i64,
    checkpoint_value: i64,
    last_message_id: Option<i64>,
    enabled: bool,
    run_solo: bool,
    run_no_fail: bool,
}

fn sequence_of(kind: &str, start: i64, step: i64) -> Sequence {
    Sequence::from_db(kind, start, step).unwrap_or(Sequence::Step { start, step })
}

fn rules_from(
    system: NumberSystem,
    sequence: Sequence,
    consecutive: i16,
    fail_action: &str,
    checkpoint_every: i64,
    cooldown_secs: i32,
) -> Rules {
    Rules {
        system,
        sequence,
        consecutive: u8::try_from(consecutive).unwrap_or(1),
        checkpoint_every: if fail_action == "checkpoint" {
            checkpoint_every
        } else {
            0
        },
        cooldown_secs,
    }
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
                checkpoint_idx: row.checkpoint_idx,
                checkpoint_value: row.checkpoint_value,
            },
            rules: rules_from(
                NumberSystem::from_db(&row.system).unwrap_or_default(),
                sequence_of(&row.sequence, row.start, row.step),
                row.consecutive,
                &row.fail_action,
                row.checkpoint_every,
                row.cooldown_secs,
            ),
            system: NumberSystem::from_db(&row.system).unwrap_or_default(),
            last_message_id: row.last_message_id,
            enabled: row.enabled,
            run_solo: row.run_solo,
            run_no_fail: row.run_no_fail,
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

async fn record_count(
    tx: &mut Transaction<'_, Postgres>,
    slot: Slot,
    channel_id: i64,
    user_id: i64,
    guild_id: i64,
    ranked: bool,
) -> Result<(bool, i64)> {
    let ranked = i64::from(ranked);
    let user_correct = sqlx::query_scalar!(
        "INSERT INTO counting_user_stats (channel_id, user_id, guild_id, correct, streak, best_streak, last_count_at, ranked)
        VALUES ($1, $2, $3, 1, 1, 1, now(), $4::bigint)
        ON CONFLICT (channel_id, user_id) DO UPDATE SET
            ranked = counting_user_stats.ranked + $4::bigint,
            correct = counting_user_stats.correct + 1,
            streak = counting_user_stats.streak + 1,
            best_streak = GREATEST(counting_user_stats.best_streak, counting_user_stats.streak + 1),
            last_count_at = now()
        RETURNING correct",
        channel_id,
        user_id,
        guild_id,
        ranked
    )
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query!(
        "INSERT INTO counting_monthly (channel_id, month, user_id, guild_id, correct, ranked)
        VALUES ($1, date_trunc('month', now() AT TIME ZONE 'UTC')::date, $2, $3, 1, $4::bigint)
        ON CONFLICT (channel_id, month, user_id) DO UPDATE SET
            correct = counting_monthly.correct + 1,
            ranked = counting_monthly.ranked + $4::bigint",
        channel_id,
        user_id,
        guild_id,
        ranked
    )
    .execute(&mut **tx)
    .await?;
    let earned = sqlx::query_scalar!(
        "INSERT INTO counting_user_saves (slot, user_id, quarters, last_earned)
        VALUES ($3, $1, 1, (now() AT TIME ZONE 'UTC')::date)
        ON CONFLICT (slot, user_id) DO UPDATE SET
            quarters = LEAST(counting_user_saves.quarters + 1, $2),
            last_earned = EXCLUDED.last_earned
        WHERE counting_user_saves.last_earned IS DISTINCT FROM EXCLUDED.last_earned
            AND counting_user_saves.quarters < $2
        RETURNING quarters",
        user_id,
        PERSONAL_CAP_QUARTERS,
        slot.as_str()
    )
    .fetch_optional(&mut **tx)
    .await?;
    let bump = |stat, amount| Bump { user: user_id, stat, amount };
    ledger::add(&mut *tx, slot, Some(guild_id), Some(channel_id), &[
        bump(COUNTS, 1),
        bump(RANKED, ranked),
    ])
    .await?;
    Ok((earned.is_some(), user_correct))
}

pub async fn apply(
    pool: &PgPool,
    channel_id: i64,
    sub: Submission,
) -> Result<Option<Applied>> {
    let Submission {
        user_id,
        message_id,
        value,
        alt,
        lenient,
        system: submitted,
        pro,
        bot,
    } = sub;
    let mut tx = pool.begin().await?;
    let Some(row) = sqlx::query!(
        "SELECT guild_id, slot, idx, current, best, fails, recent_user_ids, system, sequence, start, step, consecutive,
            fail_action, checkpoint_every, cooldown_secs, checkpoint_idx, checkpoint_value, fail_role_id, fail_role_secs,
            timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs,
            run_solo, run_no_fail,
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
    let Ok(slot) = row.slot.parse::<Slot>() else {
        return Ok(None);
    };
    let ranked = !(row.run_solo || row.run_no_fail);
    let Some(system) = NumberSystem::from_db(&row.system) else {
        return Ok(None);
    };
    if system != submitted {
        return Ok(Some(Applied {
            verdict: Verdict::Ignored,
            earned_quarter: false,
            system,
        }));
    }
    let rules = rules_from(
        system,
        sequence_of(&row.sequence, row.start, row.step),
        row.consecutive,
        &row.fail_action,
        row.checkpoint_every,
        row.cooldown_secs,
    );
    let state = CountState {
        idx: row.idx,
        current: row.current,
        best: row.best,
        fails: row.fails,
        recent: row.recent_user_ids,
        record_run: row.record_run,
        checkpoint_idx: row.checkpoint_idx,
        checkpoint_value: row.checkpoint_value,
    };

    let since = if rules.cooldown_secs > 0 {
        sqlx::query_scalar!(
            "SELECT EXTRACT(EPOCH FROM (clock_timestamp() - last_count_at))::bigint
            FROM counting_user_stats WHERE channel_id = $1 AND user_id = $2",
            channel_id,
            user_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .flatten()
    } else {
        None
    };

    let value = match alt {
        Some(alt) if engine::expected(&state, rules) == Some(alt) => alt,
        _ => value,
    };

    let mut earned_quarter = false;
    let turn = Turn { user_id, value, since_last_secs: since, lenient };
    let verdict = match engine::judge(&state, rules, turn) {
        Judgement::Correct { next, new_record } => {
            sqlx::query!(
                "UPDATE counting_channels SET idx = $2, current = $3, best = $4,
                    best_at = CASE WHEN $4 > best THEN clock_timestamp() ELSE best_at END,
                    recent_user_ids = $5, last_message_id = $6,
                    checkpoint_idx = $7, checkpoint_value = $8
                WHERE channel_id = $1",
                channel_id,
                next.idx,
                next.current,
                next.best,
                &next.recent,
                message_id,
                next.checkpoint_idx,
                next.checkpoint_value
            )
            .execute(&mut *tx)
            .await?;
            let (earned, user_correct) =
                record_count(&mut tx, slot, channel_id, user_id, guild_id, ranked)
                    .await?;
            earned_quarter = earned;
            Verdict::Counted {
                value,
                idx: next.idx,
                next: next_of(&next, rules),
                new_record,
                user_correct,
            }
        },
        Judgement::Completed { next, reached, new_record } => {
            sqlx::query!(
                "INSERT INTO counting_runs (channel_id, guild_id, started_at, ended_at, reached, last_value, ruined_by, reason, solo, no_fail)
                SELECT channel_id, guild_id, run_started_at, clock_timestamp(), $2, $3, NULL, 'completed', run_solo, run_no_fail
                FROM counting_channels WHERE channel_id = $1",
                channel_id,
                reached,
                value
            )
            .execute(&mut *tx)
            .await?;
            sqlx::query!(
                "UPDATE counting_channels SET idx = 0, current = 0, best = $2,
                    best_at = CASE WHEN $2 > best THEN clock_timestamp() ELSE best_at END,
                    recent_user_ids = '{}', last_message_id = NULL,
                    run_started_at = clock_timestamp(), checkpoint_idx = 0, checkpoint_value = 0,
                    run_solo = (consecutive = 0), run_no_fail = (fail_action = 'checkpoint')
                WHERE channel_id = $1",
                channel_id,
                next.best
            )
            .execute(&mut *tx)
            .await?;
            let (earned, user_correct) =
                record_count(&mut tx, slot, channel_id, user_id, guild_id, ranked)
                    .await?;
            earned_quarter = earned;
            Verdict::Completed {
                value,
                reached,
                restart: next_of(&next, rules),
                new_record,
                user_correct,
            }
        },
        Judgement::Ignored => Verdict::Ignored,
        Judgement::Wrong(reason) => {
            let personal = sqlx::query_scalar!(
                "SELECT quarters FROM counting_user_saves WHERE slot = $1 AND user_id = $2 FOR UPDATE",
                slot.as_str(),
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
                if pro {
                    saves::refill_if_due(&mut *tx, slot, guild_id).await?;
                }
                sqlx::query_scalar!(
                    "SELECT quarters FROM counting_guild_saves WHERE slot = $1 AND guild_id = $2 FOR UPDATE",
                    slot.as_str(),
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
                            "UPDATE counting_user_saves SET quarters = quarters - $3
                            WHERE slot = $1 AND user_id = $2 RETURNING quarters",
                            slot.as_str(),
                            user_id,
                            QUARTERS_PER_SAVE
                        )
                        .fetch_one(&mut *tx)
                        .await?
                    },
                    SaveSource::Guild => {
                        sqlx::query_scalar!(
                            "UPDATE counting_guild_saves SET quarters = quarters - $3
                            WHERE slot = $1 AND guild_id = $2 RETURNING quarters",
                            slot.as_str(),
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
                let after = engine::after_fail(&state, rules);
                sqlx::query!(
                    "INSERT INTO counting_runs (channel_id, guild_id, started_at, ended_at, reached, last_value, ruined_by, reason, solo, no_fail)
                    SELECT channel_id, guild_id, run_started_at, clock_timestamp(), $2, $3, $4, $5, run_solo, run_no_fail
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
                    "UPDATE counting_channels SET idx = $2, current = $3,
                        checkpoint_idx = $4, checkpoint_value = $5, recent_user_ids = '{}',
                        last_message_id = NULL, fails = $6, run_started_at = clock_timestamp(),
                        run_solo = (consecutive = 0),
                        run_no_fail = (fail_action = 'checkpoint' OR $2::bigint > 0)
                    WHERE channel_id = $1",
                    channel_id,
                    after.idx,
                    after.current,
                    after.checkpoint_idx,
                    after.checkpoint_value,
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
                let ruined_by_recent = if let Some(window) =
                    row.timeout_role_id.map(|_| row.timeout_window_secs)
                {
                    sqlx::query_scalar!(
                        r#"SELECT COUNT(*) AS "count!" FROM counting_runs
                        WHERE channel_id = $1 AND ruined_by = $2
                            AND ended_at > clock_timestamp() - make_interval(secs => $3)"#,
                        channel_id,
                        user_id,
                        f64::from(window)
                    )
                    .fetch_one(&mut *tx)
                    .await?
                } else {
                    0
                };
                let timeout = row
                    .timeout_role_id
                    .filter(|_| ruined_by_recent >= i64::from(row.timeout_fails))
                    .map(|role_id| FailRole { role_id, secs: row.timeout_secs });
                Verdict::Failed {
                    reason,
                    reached: state.idx,
                    last_value: state.current,
                    best: state.best,
                    restart: next_of(&after, rules),
                    checkpoint: after.idx > 0,
                    fail_role: row.fail_role_id.map(|role_id| FailRole {
                        role_id,
                        secs: row.fail_role_secs,
                    }),
                    ruined_by_recent,
                    timeout,
                }
            }
        },
        Judgement::WrongStart { expected } => Verdict::WrongStart { expected },
        Judgement::Cooldown { remaining_secs } => {
            Verdict::Cooldown { remaining_secs }
        },
    };

    let sent = CountMessage {
        guild: GuildId::new(as_u64(guild_id)),
        channel: GenericChannelId::new(as_u64(channel_id)),
        message: MessageId::new(as_u64(message_id)),
        author: UserId::new(as_u64(user_id)),
        bot,
    };
    if let Some(event) = counted(sent, slot, &verdict) {
        activity::enqueue(&mut tx, slice::from_ref(&event)).await?;
    }

    tx.commit().await?;
    Ok(Some(Applied { verdict, earned_quarter, system }))
}

pub async fn channel(pool: &PgPool, channel_id: i64) -> Result<Option<ChannelRow>> {
    let row = sqlx::query_as!(
        RawChannel,
        "SELECT channel_id, guild_id, idx, current, best, fails, recent_user_ids, system, sequence, start, step, consecutive,
            fail_action, checkpoint_every, cooldown_secs, checkpoint_idx, checkpoint_value, last_message_id, enabled,
            run_solo, run_no_fail,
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
        "SELECT channel_id, guild_id, idx, current, best, fails, recent_user_ids, system, sequence, start, step, consecutive,
            fail_action, checkpoint_every, cooldown_secs, checkpoint_idx, checkpoint_value, last_message_id, enabled,
            run_solo, run_no_fail,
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
        system: row.system,
    }))
}

struct Locked {
    system: String,
    sequence: String,
    start: i64,
    step: i64,
    idx: i64,
    current: i64,
}

async fn lock_channel(
    tx: &mut Transaction<'_, Postgres>,
    guild_id: i64,
    channel_id: i64,
) -> Result<Locked> {
    sqlx::query_as!(
        Locked,
        "SELECT system, sequence, start, step, idx, current FROM counting_channels
        WHERE channel_id = $1 AND guild_id = $2 AND enabled FOR UPDATE",
        channel_id,
        guild_id
    )
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)
}

async fn reset_run(
    tx: &mut Transaction<'_, Postgres>,
    channel_id: i64,
    locked: &Locked,
) -> Result<()> {
    if locked.idx > 0 {
        sqlx::query!(
            "INSERT INTO counting_runs (channel_id, guild_id, started_at, ended_at, reached, last_value, ruined_by, reason, solo, no_fail)
            SELECT channel_id, guild_id, run_started_at, clock_timestamp(), $2, $3, NULL, 'admin_reset', run_solo, run_no_fail
            FROM counting_channels WHERE channel_id = $1",
            channel_id,
            locked.idx,
            locked.current
        )
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query!(
        "UPDATE counting_channels SET idx = 0, current = 0, recent_user_ids = '{}',
            last_message_id = NULL, run_started_at = clock_timestamp(),
            checkpoint_idx = 0, checkpoint_value = 0,
            run_solo = (consecutive = 0), run_no_fail = (fail_action = 'checkpoint')
        WHERE channel_id = $1",
        channel_id
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub async fn set_mode(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    system: Option<NumberSystem>,
    sequence: Option<Sequence>,
    by: Editor,
) -> Result<ChannelRow> {
    let mut tx = pool.begin().await?;
    area(channel_id).lock(&mut tx, guild_id).await?;
    let locked = lock_channel(&mut tx, guild_id, channel_id).await?;
    let old_system = NumberSystem::from_db(&locked.system).unwrap_or_default();
    let old_sequence =
        Sequence::from_db(&locked.sequence, locked.start, locked.step)
            .unwrap_or_default();
    let system = system.unwrap_or(old_system);
    let sequence = sequence.unwrap_or(old_sequence);
    if matches!(sequence, Sequence::Step { step: 0, .. }) {
        return Err(CountingError::InvalidStep);
    }
    if !(1..=2).all(|n| sequence.nth(n).is_some_and(|term| system.represents(term)))
    {
        return Err(CountingError::Unrepresentable);
    }
    reset_run(&mut tx, channel_id, &locked).await?;
    let (kind, start, step) = sequence.columns();
    sqlx::query!(
        "UPDATE counting_channels SET system = $2, sequence = $3, start = $4, step = $5
        WHERE channel_id = $1",
        channel_id,
        system.as_db(),
        kind,
        start,
        step
    )
    .execute(&mut *tx)
    .await?;
    let shown = |system: NumberSystem, sequence: Sequence, count: String| {
        [
            ("Number system", Shown::plain(system.label())),
            ("Sequence", Shown::plain(sequence.describe())),
            ("Count", Shown::plain(count)),
        ]
    };
    // A count of 0 is written differently by some systems but hasn't changed.
    let counted_in = if locked.current == 0 { system } else { old_system };
    let lines = changes(
        &shown(old_system, old_sequence, counted_in.format(locked.current)),
        &shown(system, sequence, system.format(0)),
    );
    area(channel_id).log(&mut tx, guild_id, by, &lines).await?;
    tx.commit().await?;
    channel(pool, channel_id).await?.ok_or(CountingError::NotCountingChannel)
}

pub async fn set_count(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    value: Option<i64>,
    by: Editor,
) -> Result<ChannelRow> {
    let mut tx = pool.begin().await?;
    area(channel_id).lock(&mut tx, guild_id).await?;
    let locked = lock_channel(&mut tx, guild_id, channel_id).await?;
    let current = apply_set_count(&mut tx, channel_id, &locked, value).await?;
    let system = NumberSystem::from_db(&locked.system).unwrap_or_default();
    let field = |count| [("Count", Shown::plain(system.format(count)))];
    let lines = changes(&field(locked.current), &field(current));
    area(channel_id).log(&mut tx, guild_id, by, &lines).await?;
    tx.commit().await?;
    channel(pool, channel_id).await?.ok_or(CountingError::NotCountingChannel)
}

pub async fn set_count_if(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    expected_idx: i64,
    expected_current: i64,
    value: i64,
) -> Result<Option<ChannelRow>> {
    let mut tx = pool.begin().await?;
    let locked = lock_channel(&mut tx, guild_id, channel_id).await?;
    if locked.idx != expected_idx || locked.current != expected_current {
        return Ok(None);
    }
    let target_idx = target_of(&locked, Some(value))?.0;
    if target_idx == locked.idx {
        return Ok(None);
    }
    apply_set_count(&mut tx, channel_id, &locked, Some(value)).await?;
    tx.commit().await?;
    channel(pool, channel_id).await
}

fn target_of(locked: &Locked, value: Option<i64>) -> Result<(i64, i64)> {
    let system = NumberSystem::from_db(&locked.system)
        .ok_or(CountingError::NotCountingChannel)?;
    let sequence = Sequence::from_db(&locked.sequence, locked.start, locked.step)
        .unwrap_or_default();
    match value {
        None => Ok((0, 0)),
        Some(value) => {
            Ok((engine::set_count_target(system, sequence, value)?, value))
        },
    }
}

async fn apply_set_count(
    tx: &mut Transaction<'_, Postgres>,
    channel_id: i64,
    locked: &Locked,
    value: Option<i64>,
) -> Result<i64> {
    let (target_idx, target_current) = target_of(locked, value)?;
    reset_run(tx, channel_id, locked).await?;
    sqlx::query!(
        "UPDATE counting_channels SET idx = $2, current = $3,
            run_no_fail = run_no_fail OR $2::bigint > 0
        WHERE channel_id = $1",
        channel_id,
        target_idx,
        target_current
    )
    .execute(&mut **tx)
    .await?;
    Ok(target_current)
}

pub async fn set_last_message(
    pool: &PgPool,
    channel_id: i64,
    from: i64,
    to: i64,
) -> Result<bool> {
    let changed = sqlx::query!(
        "UPDATE counting_channels SET last_message_id = $3
        WHERE channel_id = $1 AND last_message_id = $2",
        channel_id,
        from,
        to
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(changed > 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunEnd {
    WrongNumber,
    DoubleCount,
    AdminReset,
    Migrated,
    Completed,
}

impl RunEnd {
    #[must_use]
    pub fn from_db(s: &str) -> Option<Self> {
        match s {
            "wrong_number" => Some(Self::WrongNumber),
            "double_count" => Some(Self::DoubleCount),
            "admin_reset" => Some(Self::AdminReset),
            "migrated" => Some(Self::Migrated),
            "completed" => Some(Self::Completed),
            _ => None,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WrongNumber => "Wrong number",
            Self::DoubleCount => "Double count",
            Self::AdminReset => "Reset by an admin",
            Self::Migrated => "Migrated",
            Self::Completed => "Completed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunRecord {
    pub id: i64,
    pub reached: i64,
    pub ended_secs: i64,
    pub end: RunEnd,
    pub ruined_by: Option<i64>,
    pub ranked: bool,
}

pub async fn recent_runs(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    limit: i64,
) -> Result<Vec<RunRecord>> {
    let rows = sqlx::query!(
        r#"SELECT id, reached, EXTRACT(EPOCH FROM ended_at)::bigint AS "ended_secs!",
            reason, ruined_by, (NOT solo AND NOT no_fail) AS "ranked!"
        FROM (
            SELECT * FROM counting_runs
            WHERE channel_id = $1 AND guild_id = $2
            ORDER BY id DESC LIMIT $3
        ) recent
        ORDER BY id"#,
        channel_id,
        guild_id,
        limit.clamp(1, 100)
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            Some(RunRecord {
                id: row.id,
                reached: row.reached,
                ended_secs: row.ended_secs,
                end: RunEnd::from_db(&row.reason)?,
                ruined_by: row.ruined_by,
                ranked: row.ranked,
            })
        })
        .collect())
}
