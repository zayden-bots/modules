use std::sync::Arc;

use sqlx::PgPool;
use zayden_core::{CronJob, CronResult, Identity};

use super::review;
use crate::state::PartyState;

// Temporary: posts answers from rounds started before live review shipped.
// Remove this module and its job in the next update.
const ID: &str = "party_trivia_review_backfill";
const SCHEDULE: &str = "0 * * * * * *";

pub(crate) fn cron_job(state: Arc<PartyState>, me: Identity) -> CronResult {
    let slot = me.slot;
    let application_id = me.application_i64();
    CronJob::new(ID, SCHEDULE).map(|job| {
        job.set_action(move |ctx: serenity::all::Context, pool: PgPool| {
            let state = Arc::clone(&state);
            async move {
                if let Err(error) =
                    review::backfill(&state, &ctx.http, &pool, slot, application_id)
                        .await
                {
                    tracing::error!(?error, "trivia review backfill failed");
                }
            }
        })
    })
}
