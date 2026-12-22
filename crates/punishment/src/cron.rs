use std::sync::Arc;

use serenity::all::Context;
use serenity::http::Http;
use sqlx::PgPool;
use zayden_core::{CronJob, CronResult, Identity};

use crate::error::Result;
use crate::state::PunishmentState;
use crate::{report, store};

const ID: &str = "punishment_sweep";
const SCHEDULE: &str = "0 * * * * * *";

pub(crate) fn cron_job(state: Arc<PunishmentState>, me: Identity) -> CronResult {
    CronJob::new(ID, SCHEDULE).map(|job| {
        job.set_action(move |ctx: Context, pool: PgPool| {
            let state = Arc::clone(&state);
            async move {
                if let Err(error) = sweep(&state, &ctx.http, &pool, me).await {
                    tracing::error!(?error, "punishment sweep failed");
                }
            }
        })
    })
}

async fn sweep(
    state: &PunishmentState,
    http: &Http,
    pool: &PgPool,
    me: Identity,
) -> Result<()> {
    let application = me.application_i64();
    for guild_id in store::expire_due(pool, me.slot, application).await? {
        state.forget(guild_id, me.slot).await;
    }
    report::deliver_due(http, pool, me.slot, application, None).await
}
