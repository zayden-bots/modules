use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use zayden_app::tasks::{NewTask, ScheduledTasks};
use zayden_core::after_now;

use crate::store::{Listing, Trade};

/// Brings a post on Discord in line with its row.
pub const SYNC: &str = "market.sync";
/// Asks the other side to confirm a trade.
pub const ASK: &str = "market.ask";

/// Several changes in a row then cost one rename, and what is said in the thread
/// about a change comes before the lock.
const SETTLE: SignedDuration = SignedDuration::from_secs(5);
const RETRY: SignedDuration = SignedDuration::from_mins(1);
/// Doublings of `RETRY`, so a long outage is retried about hourly.
const BACKOFF: u32 = 6;
/// With `BACKOFF` this is about a day.
pub const MAX_RETRIES: u32 = 28;
/// How long Discord's limit on renames lasts.
pub const RENAME_LIMIT: SignedDuration = SignedDuration::from_mins(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPayload {
    pub listing: i64,
    /// Syncs since the last change that didn't finish.
    pub attempt: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskPayload {
    pub trade: i64,
    pub reminder: bool,
}

fn encode(payload: impl Serialize) -> sqlx::Result<serde_json::Value> {
    serde_json::to_value(payload).map_err(|e| sqlx::Error::Encode(Box::new(e)))
}

async fn sync_after(
    conn: &mut PgConnection,
    listing: &Listing,
    attempt: u32,
    delay: SignedDuration,
) -> sqlx::Result<bool> {
    let task = NewTask {
        kind: SYNC,
        key: format!("market:{}", listing.id),
        run_at: after_now(delay),
        payload: encode(SyncPayload { listing: listing.id, attempt })?,
    };
    ScheduledTasks::upsert_for_guild(conn, listing.guild, listing.slot, &task).await
}

/// Call it in the transaction that changed the listing.
pub async fn queue_sync(
    conn: &mut PgConnection,
    listing: &Listing,
) -> sqlx::Result<()> {
    sync_after(conn, listing, 0, SETTLE).await?;
    Ok(())
}

/// Queues a sync again that got to its `attempt`, after `delay` or a growing one;
/// `false` when it has been tried for long enough.
pub async fn retry_sync(
    conn: &mut PgConnection,
    listing: &Listing,
    attempt: u32,
    delay: Option<SignedDuration>,
) -> sqlx::Result<bool> {
    if attempt >= MAX_RETRIES {
        return Ok(false);
    }
    let delay = delay.unwrap_or_else(|| RETRY * 2_i32.pow(attempt.min(BACKOFF)));
    sync_after(conn, listing, attempt + 1, delay).await
}

/// Call it in the transaction that named the partner or marked the reminder.
pub async fn queue_ask(
    conn: &mut PgConnection,
    trade: &Trade,
    reminder: bool,
) -> sqlx::Result<()> {
    let step = if reminder { "reminder" } else { "ask" };
    let task = NewTask {
        kind: ASK,
        key: format!("market:{}:{step}", trade.id),
        run_at: Timestamp::now(),
        payload: encode(AskPayload { trade: trade.id, reminder })?,
    };
    ScheduledTasks::upsert_for_guild(conn, trade.guild, trade.slot, &task).await?;
    Ok(())
}
