use contracts::{Activity, ActivityEvent, activity};
use jiff::Timestamp;
use serenity::all::{GuildId, ThreadId, UserId};
use sqlx::PgPool;
use tracing::warn;
use zayden_app::applications::Slot;
use zayden_core::{Identity, as_u64};

use crate::idle::ThreadActivity;

/// Who a solved ticket rewards. Replies from other bots never set `helper`. With the
/// bot on record as the opener, the person who opened it is unknown.
#[must_use]
pub fn rewarded_helper(
    opener: UserId,
    helper: Option<UserId>,
    me: UserId,
) -> Option<UserId> {
    helper.filter(|&helper| opener != me && helper != opener && helper != me)
}

#[must_use]
pub fn ticket_solved(
    guild: GuildId,
    slot: Slot,
    helper: UserId,
    thread: ThreadId,
) -> ActivityEvent {
    ActivityEvent {
        guild,
        slot,
        user: helper,
        at: Timestamp::now(),
        key: format!("ticket:{thread}"),
        channel: Some(thread.widen()),
        announce: false,
        kind: Activity::TicketSolved,
    }
}

/// The ticket is already solved, so a failure here only costs the reward.
pub(crate) async fn reward_helper(
    pool: &PgPool,
    me: Identity,
    guild: GuildId,
    thread: ThreadId,
) {
    let row = match ThreadActivity::find(pool, thread).await {
        Ok(Some(row)) => row,
        Ok(None) => return,
        Err(error) => {
            warn!(?error, %thread, "could not read the ticket's helper");
            return;
        },
    };
    let helper = row.helper_id.map(|id| UserId::new(as_u64(id)));
    let Some(helper) = rewarded_helper(row.op(), helper, me.user_id) else {
        return;
    };
    let event = ticket_solved(guild, me.slot, helper, thread);
    let queued = match pool.acquire().await {
        Ok(mut conn) => activity::enqueue(&mut conn, &[event]).await,
        Err(error) => Err(error.into()),
    };
    if let Err(error) = queued {
        warn!(?error, %thread, "could not queue the ticket's reward");
    }
}
