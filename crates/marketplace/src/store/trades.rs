use jiff::{SignedDuration, Timestamp};
use sqlx::{PgConnection, PgExecutor};
use zayden_app::applications::Slot;
use zayden_app::reputation::{self, Happened, Member};
use zayden_app::restrictions::{self, Action};

use super::interest::is_interested;
use super::listings::{CloseReason, Listing, Status, get, lock};
use super::stored;
use crate::fields::Kind;
use crate::tasks::{queue_ask, queue_sync};
use crate::{ID, history, log};

const CONFIRM_WITHIN: SignedDuration = SignedDuration::from_hours(30 * 24);
/// How long before the end the reminder goes out.
const REMIND_BEFORE: SignedDuration = SignedDuration::from_hours(7 * 24);
/// Longer than `REMIND_BEFORE`, so no reminder is due before the next hold.
const HOLD: SignedDuration = SignedDuration::from_hours(7 * 24 + 1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeStatus {
    Waiting,
    Confirmed,
    Declined,
    Lapsed,
    Void,
}

impl TradeStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Confirmed => "confirmed",
            Self::Declined => "declined",
            Self::Lapsed => "lapsed",
            Self::Void => "void",
        }
    }

    fn parse(key: &str) -> Option<Self> {
        [Self::Waiting, Self::Confirmed, Self::Declined, Self::Lapsed, Self::Void]
            .into_iter()
            .find(|status| status.as_str() == key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Owner,
    Partner,
}

impl Side {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Partner => "partner",
        }
    }

    fn parse(key: &str) -> Option<Self> {
        [Self::Owner, Self::Partner].into_iter().find(|side| side.as_str() == key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trade {
    pub id: i64,
    pub guild: i64,
    pub slot: Slot,
    pub listing: i64,
    pub kind: Kind,
    pub owner: i64,
    pub partner: i64,
    pub named_by: Side,
    pub status: TradeStatus,
    pub confirm_by: Timestamp,
}

impl Trade {
    #[must_use]
    pub const fn claimant(&self) -> i64 {
        match self.named_by {
            Side::Owner => self.owner,
            Side::Partner => self.partner,
        }
    }

    #[must_use]
    pub const fn asked(&self) -> i64 {
        match self.named_by {
            Side::Owner => self.partner,
            Side::Partner => self.owner,
        }
    }
}

struct Row {
    id: i64,
    guild_id: i64,
    slot: String,
    listing_id: i64,
    kind: String,
    owner_id: i64,
    partner_id: i64,
    named_by: String,
    status: String,
    confirm_by: jiff_sqlx::Timestamp,
}

impl TryFrom<Row> for Trade {
    type Error = sqlx::Error;

    fn try_from(row: Row) -> sqlx::Result<Self> {
        Ok(Self {
            id: row.id,
            guild: row.guild_id,
            slot: stored(row.slot.parse::<Slot>().ok(), "slot")?,
            listing: row.listing_id,
            kind: stored(Kind::parse(&row.kind), "kind")?,
            owner: row.owner_id,
            partner: row.partner_id,
            named_by: stored(Side::parse(&row.named_by), "named_by")?,
            status: stored(TradeStatus::parse(&row.status), "status")?,
            confirm_by: row.confirm_by.to_jiff(),
        })
    }
}

pub async fn trade(
    executor: impl PgExecutor<'_>,
    id: i64,
) -> sqlx::Result<Option<Trade>> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT id, guild_id, slot, listing_id, kind, owner_id, partner_id, named_by,
                  status, confirm_by AS "confirm_by: jiff_sqlx::Timestamp"
           FROM market_trades WHERE id = $1"#,
        id
    )
    .fetch_optional(executor)
    .await?;
    row.map(Trade::try_from).transpose()
}

pub async fn has_waiting(
    executor: impl PgExecutor<'_>,
    listing: i64,
) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM market_trades
               WHERE listing_id = $1 AND status = 'waiting'
           ) AS "waiting!""#,
        listing
    )
    .fetch_one(executor)
    .await
}

pub async fn waiting_for(
    executor: impl PgExecutor<'_>,
    asked: Member,
    limit: i64,
) -> sqlx::Result<Vec<Trade>> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT id, guild_id, slot, listing_id, kind, owner_id, partner_id, named_by,
                  status, confirm_by AS "confirm_by: jiff_sqlx::Timestamp"
           FROM market_trades
           WHERE guild_id = $1 AND slot = $2 AND status = 'waiting'
               AND CASE named_by WHEN 'owner' THEN partner_id ELSE owner_id END = $3
           ORDER BY confirm_by, id
           LIMIT $4"#,
        asked.guild,
        asked.slot.as_str(),
        asked.user,
        limit
    )
    .fetch_all(executor)
    .await?;
    rows.into_iter().map(Trade::try_from).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Named {
    Asked(Trade),
    /// Promised to someone already, or closed.
    NotOpen,
    NotInterested,
    /// Has a trade on this post that waits or is confirmed.
    Already,
    Refused,
    Restricted,
}

async fn lock_open(
    conn: &mut PgConnection,
    listing: i64,
) -> sqlx::Result<Option<Listing>> {
    let listing = lock(conn, listing).await?;
    Ok(listing.filter(|listing| listing.status == Status::Open))
}

pub async fn name_partner(
    conn: &mut PgConnection,
    listing: i64,
    partner: i64,
    everything: bool,
) -> sqlx::Result<Named> {
    let Some(listing) = lock_open(&mut *conn, listing).await? else {
        return Ok(Named::NotOpen);
    };
    let named = record(&mut *conn, &listing, partner, Side::Owner).await?;
    if everything && matches!(named, Named::Asked(_)) {
        promise(conn, listing).await?;
    }
    Ok(named)
}

pub async fn claim(
    conn: &mut PgConnection,
    listing: i64,
    partner: i64,
) -> sqlx::Result<Named> {
    let Some(listing) = lock_open(&mut *conn, listing).await? else {
        return Ok(Named::NotOpen);
    };
    let refused = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM market_trades
               WHERE listing_id = $1 AND partner_id = $2 AND named_by = 'partner'
                   AND status IN ('declined', 'void')
           ) AS "refused!""#,
        listing.id,
        partner
    )
    .fetch_one(&mut *conn)
    .await?;
    if refused {
        return Ok(Named::Refused);
    }
    record(conn, &listing, partner, Side::Partner).await
}

async fn promise(conn: &mut PgConnection, listing: Listing) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE market_listings SET status = 'pending' WHERE id = $1",
        listing.id
    )
    .execute(&mut *conn)
    .await?;
    let listing = Listing { status: Status::Pending, ..listing };
    queue_sync(conn, &listing).await
}

async fn record(
    conn: &mut PgConnection,
    listing: &Listing,
    partner: i64,
    by: Side,
) -> sqlx::Result<Named> {
    let sides = [listing.owner, partner];
    if !restrictions::among(&mut *conn, listing.guild, &sides, Action::Trade)
        .await?
        .is_empty()
    {
        return Ok(Named::Restricted);
    }

    let id = sqlx::query_scalar!(
        "INSERT INTO market_trades
             (slot, guild_id, listing_id, kind, owner_id, partner_id, named_by,
              confirm_by)
         SELECT l.slot, l.guild_id, l.id, l.kind, l.owner_id, i.user_id, $4,
                now() + make_interval(secs => $3)
         FROM market_listings l
         JOIN market_interest i ON i.listing_id = l.id AND i.user_id = $2
         WHERE l.id = $1 AND l.status = 'open'
         ON CONFLICT (listing_id, partner_id)
             WHERE status IN ('waiting', 'confirmed') DO NOTHING
         RETURNING id",
        listing.id,
        partner,
        CONFIRM_WITHIN.as_secs_f64(),
        by.as_str()
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(id) = id else {
        let interested = is_interested(conn, listing.id, partner).await?;
        return Ok(if interested { Named::Already } else { Named::NotInterested });
    };
    let trade = trade(&mut *conn, id).await?.ok_or(sqlx::Error::RowNotFound)?;
    queue_ask(conn, &trade, false).await?;
    Ok(Named::Asked(trade))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    /// The item is still there.
    Reopen,
    /// The item is gone, unless someone else's answer is still open.
    Finish,
}

async fn leave_pending(
    conn: &mut PgConnection,
    listing: i64,
    after: After,
) -> sqlx::Result<()> {
    let moved = match after {
        After::Reopen => {
            sqlx::query!(
                // It may have run out meanwhile, so the owner is asked again.
                "UPDATE market_listings SET status = 'open', asked_at = NULL
                 WHERE id = $1 AND status = 'pending'",
                listing
            )
            .execute(&mut *conn)
            .await?
        },
        After::Finish => {
            sqlx::query!(
                "UPDATE market_listings
                 SET status = 'closed', closed_at = now(), close_reason = 'finished'
                 WHERE id = $1 AND status = 'pending' AND NOT EXISTS (
                     SELECT 1 FROM market_trades
                     WHERE listing_id = $1 AND status = 'waiting')",
                listing
            )
            .execute(&mut *conn)
            .await?
        },
    };
    let moved = moved.rows_affected() == 1;
    let Some(listing) = get(&mut *conn, listing).await? else {
        return Ok(());
    };
    let closed = listing.status == Status::Closed;
    if moved && closed {
        log::closed(&mut *conn, &listing, CloseReason::Finished).await?;
    }
    // A closed post is locked once no trade on it waits.
    if moved || closed {
        queue_sync(conn, &listing).await?;
    }
    Ok(())
}

pub(super) async fn settle(
    conn: &mut PgConnection,
    trade: Trade,
    status: TradeStatus,
) -> sqlx::Result<Option<Trade>> {
    let settled = sqlx::query!(
        "UPDATE market_trades SET status = $2, settled_at = now()
         WHERE id = $1 AND status = 'waiting'",
        trade.id,
        status.as_str()
    )
    .execute(&mut *conn)
    .await?;
    if settled.rows_affected() == 0 {
        return Ok(None);
    }

    let trade = Trade { status, ..trade };
    let after = match status {
        TradeStatus::Confirmed => {
            let key = history::key(trade.id);
            reputation::add(&mut *conn, &history::records(&trade, &key)).await?;
            After::Finish
        },
        TradeStatus::Lapsed => After::Finish,
        TradeStatus::Waiting | TradeStatus::Declined | TradeStatus::Void => {
            match trade.named_by {
                Side::Owner => After::Reopen,
                // It never made the post pending, so another trade did.
                Side::Partner => After::Finish,
            }
        },
    };
    leave_pending(conn, trade.listing, after).await?;
    Ok(Some(trade))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Confirm,
    ConfirmAll,
    NotMe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Settled {
    Done(Trade),
    Already,
    NotAsked,
    Restricted,
}

pub async fn answer(
    conn: &mut PgConnection,
    id: i64,
    user: i64,
    answer: Answer,
) -> sqlx::Result<Settled> {
    let Some(trade) = trade(&mut *conn, id).await? else {
        return Ok(Settled::Already);
    };
    if trade.asked() != user {
        return Ok(Settled::NotAsked);
    }
    let listing = lock(&mut *conn, trade.listing).await?;
    // Read again, because another press may have settled it before the lock.
    let waiting = self::trade(&mut *conn, id)
        .await?
        .is_some_and(|trade| trade.status == TradeStatus::Waiting);
    if !waiting {
        return Ok(Settled::Already);
    }

    let status = match answer {
        Answer::Confirm | Answer::ConfirmAll => {
            let sides = [trade.owner, trade.partner];
            if !restrictions::among(&mut *conn, trade.guild, &sides, Action::Trade)
                .await?
                .is_empty()
            {
                return Ok(Settled::Restricted);
            }
            TradeStatus::Confirmed
        },
        Answer::NotMe => TradeStatus::Declined,
    };
    if answer == Answer::ConfirmAll
        && user == trade.owner
        && let Some(listing) = listing
        && listing.status == Status::Open
    {
        promise(&mut *conn, listing).await?;
    }
    Ok(settle(conn, trade, status).await?.map_or(Settled::Already, Settled::Done))
}

pub async fn overdue(executor: impl PgExecutor<'_>) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar!(
        "SELECT id FROM market_trades
         WHERE status = 'waiting' AND confirm_by <= now()
         ORDER BY id"
    )
    .fetch_all(executor)
    .await
}

pub async fn lapse(conn: &mut PgConnection, id: i64) -> sqlx::Result<Option<Trade>> {
    let Some(trade) = trade(&mut *conn, id).await? else {
        return Ok(None);
    };
    lock(&mut *conn, trade.listing).await?;
    settle(conn, trade, TradeStatus::Lapsed).await
}

pub async fn hold(executor: impl PgExecutor<'_>) -> sqlx::Result<u64> {
    let result = sqlx::query!(
        "UPDATE market_trades t
         SET confirm_by = now() + make_interval(secs => $1), reminded_at = NULL
         FROM guild_slot_modules m
         WHERE t.status = 'waiting'
             AND t.confirm_by < now() + make_interval(secs => $1)
             AND m.guild_id = t.guild_id AND m.slot = t.slot AND m.module = $2
             AND NOT m.enabled",
        HOLD.as_secs_f64(),
        ID
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn remind(conn: &mut PgConnection) -> sqlx::Result<usize> {
    let rows = sqlx::query_as!(
        Row,
        r#"UPDATE market_trades SET reminded_at = now()
           WHERE id IN (
               SELECT id FROM market_trades
               WHERE status = 'waiting' AND reminded_at IS NULL
                   AND confirm_by > now()
                   AND confirm_by <= now() + make_interval(secs => $1)
               FOR UPDATE SKIP LOCKED)
           RETURNING id, guild_id, slot, listing_id, kind, owner_id, partner_id,
                     named_by, status, confirm_by AS "confirm_by: jiff_sqlx::Timestamp""#,
        REMIND_BEFORE.as_secs_f64()
    )
    .fetch_all(&mut *conn)
    .await?;
    let count = rows.len();
    for row in rows {
        queue_ask(&mut *conn, &Trade::try_from(row)?, true).await?;
    }
    Ok(count)
}

#[derive(Debug, Clone, Copy)]
pub struct VoidOrder<'a> {
    pub guild: i64,
    pub slot: Slot,
    pub trade: i64,
    /// The moderator.
    pub by: i64,
    pub reason: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Voided {
    Cancelled(Trade),
    Uncounted(Option<Trade>),
    Nothing,
}

pub async fn void(
    conn: &mut PgConnection,
    order: VoidOrder<'_>,
) -> sqlx::Result<Voided> {
    let found = trade(&mut *conn, order.trade)
        .await?
        .filter(|t| t.guild == order.guild && t.slot == order.slot);
    if let Some(trade) = found {
        lock(&mut *conn, trade.listing).await?;
        if let Some(trade) = settle(&mut *conn, trade, TradeStatus::Void).await? {
            return Ok(Voided::Cancelled(trade));
        }
    }

    let key = history::key(order.trade);
    let happened = Happened { guild: order.guild, slot: order.slot, key: &key };
    let records =
        reputation::void(&mut *conn, happened, order.by, order.reason).await?;
    if records == 0 {
        return Ok(Voided::Nothing);
    }
    let Some(trade) = found else {
        return Ok(Voided::Uncounted(None));
    };
    sqlx::query!(
        "UPDATE market_trades SET status = 'void', settled_at = now() WHERE id = $1",
        trade.id
    )
    .execute(&mut *conn)
    .await?;
    leave_pending(conn, trade.listing, After::Reopen).await?;
    Ok(Voided::Uncounted(Some(Trade { status: TradeStatus::Void, ..trade })))
}
