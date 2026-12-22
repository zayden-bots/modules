use std::fmt::Write;

use jiff::{SignedDuration, Timestamp};
use serenity::all::{CreateMessage, ThreadId, UserId};
use serenity::http::Http;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::{Identity, as_u64, is_transient};

use crate::error::Result;
use crate::store::{self, Report};
use crate::{embeds, thread};

const GIVE_UP_AFTER: SignedDuration = SignedDuration::from_hours(24);

/// Sends every report that is due, or just the one for `only`.
pub(crate) async fn deliver_due(
    http: &Http,
    pool: &PgPool,
    slot: Slot,
    application_id: i64,
    only: Option<i64>,
) -> Result<()> {
    for report in store::claim_reports(pool, slot, application_id, only).await? {
        deliver(http, pool, &report).await?;
    }
    Ok(())
}

pub(crate) async fn deliver_one(http: &Http, pool: &PgPool, me: Identity, id: i64) {
    if let Err(error) =
        deliver_due(http, pool, me.slot, me.application_i64(), Some(id)).await
    {
        tracing::warn!(?error, id, "punishment report failed");
    }
}

async fn deliver(http: &Http, pool: &PgPool, report: &Report) -> Result<()> {
    let issuer = UserId::new(as_u64(report.issuer_id));
    let sent = issuer
        .direct_message(http, CreateMessage::new().embed(embeds::report(report)))
        .await;

    let reached = match sent {
        Ok(_) => true,
        Err(error)
            if is_transient(&error)
                && Timestamp::now().duration_since(report.ended_at)
                    < GIVE_UP_AFTER =>
        {
            tracing::warn!(?error, id = report.id, "punishment DM will be retried");
            return Ok(());
        },
        Err(error) => {
            tracing::debug!(?error, id = report.id, "punishment DM refused");
            false
        },
    };
    store::finish_report(pool, report.id).await?;

    if let Some(id) = report.thread_id {
        let mut content =
            embeds::sign_off(report.outcome, report.done, report.target);
        if !reached {
            _ = write!(
                content,
                "\n<@{issuer}>, your DMs are closed, so I'm telling you here."
            );
        }
        let ping = (!reached).then_some(issuer);
        thread::close(http, ThreadId::new(as_u64(id)), content, ping).await;
    }
    Ok(())
}
