use contracts::{Activity, ActivityEvent};
use jiff::Timestamp;
use serenity::all::{Context, GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::tasks::Task;
use zayden_core::{CronJob, CronResult, Identity, TaskCtx, as_u64};

use super::store;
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
    store::score_round(&cx.app.db, &cx.caps, score.round_id).await?;
    Ok(())
}

/// The events for the members who answered a round correctly.
#[must_use]
pub fn correct_events(
    slot: Slot,
    guild: GuildId,
    channel: GenericChannelId,
    key: &str,
    users: &[i64],
) -> Vec<ActivityEvent> {
    let at = Timestamp::now();
    users
        .iter()
        .map(|&user| ActivityEvent {
            guild,
            slot,
            user: UserId::new(as_u64(user)),
            at,
            key: key.to_owned(),
            channel: Some(channel),
            announce: true,
            kind: Activity::AnswerCorrect,
        })
        .collect()
}
