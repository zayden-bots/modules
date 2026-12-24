use contracts::activity::{self, ActivityCx};
use contracts::{Activity, ActivityEvent};
use jiff::Timestamp;
use serenity::all::{Context, GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::tasks::Task;
use zayden_core::{CronJob, CronResult, Identity, TaskCtx, as_u64};

use super::{Round, store};
use crate::error::Result;
use crate::tasks::{self, TriviaScore};

const ID: &str = "party_trivia_scores";
const SCHEDULE: &str = "0 5 * * * * *";

/// Up to 100 revealed rounds with a correct answer not yet counted, in guilds
/// this application serves.
pub async fn unscored_rounds(
    pool: &PgPool,
    slot: Slot,
    application_id: i64,
) -> Result<Vec<i64>> {
    let rounds = sqlx::query_scalar!(
        "SELECT DISTINCT r.id
        FROM party_trivia_answers a
        JOIN party_trivia_rounds r ON r.id = a.round_id
        JOIN party_trivia_sessions s ON s.id = r.session_id
        WHERE a.verdict = 'correct' AND NOT a.scored
            AND r.revealed_at IS NOT NULL
            AND s.slot = $1
            AND serving_application(s.guild_id, $1) = $2
        ORDER BY r.id
        LIMIT 100",
        slot.as_str(),
        application_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rounds)
}

async fn sweep(pool: &PgPool, slot: Slot, application_id: i64) -> Result<()> {
    let rounds = unscored_rounds(pool, slot, application_id).await?;
    tasks::ensure_trivia_scores(pool, application_id, &rounds).await
}

/// Scores rounds left behind by a crash; cron actions have no capabilities, so
/// the work is queued as tasks.
pub(crate) fn cron_job(me: Identity) -> CronResult {
    let slot = me.slot;
    let application_id = me.application_i64();
    CronJob::new(ID, SCHEDULE).map(|job| {
        job.set_action(move |_ctx: Context, pool: PgPool| async move {
            if let Err(error) = sweep(&pool, slot, application_id).await {
                tracing::error!(?error, "trivia score sweep failed");
            }
        })
    })
}

pub(crate) async fn run_task(cx: &TaskCtx<'_>, task: &Task) -> Result<()> {
    let score: TriviaScore = task.payload()?;
    let pool = &cx.app.db;
    let Some(round) = store::round(pool, score.round_id).await? else {
        return Ok(());
    };
    let scored = store::score_round(pool, &cx.caps, round.id).await?;
    let activity = ActivityCx { http: &cx.ctx.http, app: &cx.app, caps: &cx.caps };
    emit_correct(&activity, &round, &scored).await;
    Ok(())
}

/// Tells other modules who answered a round correctly. Call it with what
/// `score_round` returned, after the members have seen the result.
pub async fn emit_correct(cx: &ActivityCx<'_>, round: &Round, users: &[i64]) {
    let at = Timestamp::now();
    let events: Vec<_> = users
        .iter()
        .map(|&user| ActivityEvent {
            guild: GuildId::new(as_u64(round.guild_id)),
            slot: round.slot,
            user: UserId::new(as_u64(user)),
            at,
            key: format!("trivia:{}", round.id),
            channel: Some(GenericChannelId::new(as_u64(round.channel_id))),
            announce: true,
            kind: Activity::AnswerCorrect,
        })
        .collect();
    activity::emit(cx, &events).await;
}
