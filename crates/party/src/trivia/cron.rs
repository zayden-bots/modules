use jiff::Timestamp;
use serenity::all::Context;
use sqlx::PgPool;
use zayden_core::{CronJob, CronResult, Identity};

use super::roles;

const ID: &str = "party_trivia_champions";
const SCHEDULE: &str = "0 5 * * * * *";

pub(crate) fn cron_job(me: Identity) -> CronResult {
    let slot = me.slot;
    let application_id = me.application_i64();
    CronJob::new(ID, SCHEDULE).map(|job| {
        job.set_action(move |ctx: Context, pool: PgPool| async move {
            if let Err(error) = roles::rotate_champions(
                &ctx.http,
                &pool,
                slot,
                application_id,
                Timestamp::now(),
            )
            .await
            {
                tracing::error!(?error, "trivia champion rotation failed");
            }
        })
    })
}
