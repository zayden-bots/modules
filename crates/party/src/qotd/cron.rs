use std::sync::Arc;

use jiff::Timestamp;
use jiff::civil::Date;
use serenity::http::Http;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::{CronJob, CronResult, Identity};

use super::{is_due, post, today};
use crate::settings::{self, PartySettings};
use crate::state::PartyState;

const ID: &str = "party_qotd";
const SCHEDULE: &str = "0 0 * * * * *";

pub(crate) fn cron_job(state: Arc<PartyState>, me: Identity) -> CronResult {
    let slot = me.slot;
    let application_id = me.application_i64();
    CronJob::new(ID, SCHEDULE).map(|job| {
        job.set_action(move |ctx: serenity::all::Context, pool: PgPool| {
            let state = Arc::clone(&state);
            async move {
                run(
                    &ctx.http,
                    &state,
                    &pool,
                    slot,
                    application_id,
                    Timestamp::now(),
                )
                .await;
            }
        })
    })
}

async fn run(
    http: &Http,
    state: &PartyState,
    pool: &PgPool,
    slot: Slot,
    application_id: i64,
    now: Timestamp,
) {
    let rows = match settings::list_qotd(pool, slot, application_id).await {
        Ok(rows) => rows,
        Err(error) => {
            tracing::error!(?error, "qotd due-row query failed");
            return;
        },
    };
    let today = today(now);
    for row in rows.iter().filter(|row| is_due(row, now)) {
        post_due(http, state, pool, row, today).await;
    }
}

async fn post_due(
    http: &Http,
    state: &PartyState,
    pool: &PgPool,
    settings: &PartySettings,
    today: Date,
) {
    let guild = settings.guild_id;
    let slot = settings.slot;

    match settings::claim_qotd(pool, guild, slot, today).await {
        Ok(true) => {},
        Ok(false) => return,
        Err(error) => {
            tracing::error!(?error, guild_id = guild, "qotd claim failed");
            return;
        },
    }
    state.settings.invalidate(guild, slot).await;

    if let Err(error) = post::post(http, state, pool, settings, today).await {
        tracing::warn!(
            ?error,
            guild_id = guild,
            "qotd post failed; retrying next hour"
        );
        if let Err(error) = settings::release_qotd(
            pool,
            guild,
            slot,
            today,
            settings.qotd_last_posted,
        )
        .await
        {
            tracing::error!(?error, guild_id = guild, "qotd release failed");
        }
        state.settings.invalidate(guild, slot).await;
    }
}
