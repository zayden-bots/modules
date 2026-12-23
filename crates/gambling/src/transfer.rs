use contracts::eligibility::{eligible_at, is_eligible};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use jiff_sqlx::ToSqlx;
use serenity::all::{GenericChannelId, UserId};
use sqlx::PgConnection;
use zayden_app::applications::Slot;
use zayden_core::as_i64;

use crate::events::{Dispatch, Event, EventRow, SendEvent};
use crate::{GamblingError, Result, START_AMOUNT, tomorrow};

/// The coins have already moved, so a failure must not look like a failed transfer.
pub(crate) async fn fire_goals(
    dispatch: &Dispatch<'_>,
    channel: GenericChannelId,
    row: &mut dyn EventRow,
    event: SendEvent,
) {
    if let Err(error) = dispatch.fire_and_pay(channel, row, Event::Send(event)).await
    {
        tracing::error!(?error, "goals after a transfer failed");
    }
}

/// Counts a transfer against both members' daily limits.
#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
)]
pub async fn reserve(
    conn: &mut PgConnection,
    slot: Slot,
    sender: UserId,
    recipient: UserId,
    amount: i64,
    now: Timestamp,
) -> Result<()> {
    if amount == 0 {
        return Err(GamblingError::ZeroAmount);
    }
    if amount < 0 {
        return Err(GamblingError::NegativeAmount);
    }
    for (user, yours) in [(sender, true), (recipient, false)] {
        if !is_eligible(user, now) {
            let at = eligible_at(user).as_second();
            return Err(GamblingError::AccountTooNew { yours, at });
        }
    }

    let sender = as_i64(sender.get());
    let recipient = as_i64(recipient.get());
    let users = [sender, recipient];
    let day = now.to_zoned_datetime(TimeZone::UTC).date().to_sqlx();

    sqlx::query!(
        "DELETE FROM gambling_transfers
         WHERE slot = $1 AND user_id = ANY($2) AND day < $3",
        slot.as_str(),
        &users,
        day as jiff_sqlx::Date
    )
    .execute(&mut *conn)
    .await?;

    // Every transfer takes these rows in user id order, so opposite ones can't
    // deadlock.
    sqlx::query!(
        "INSERT INTO gambling_transfers (slot, user_id, day)
         SELECT $1, u.user_id, $3 FROM UNNEST($2::bigint[]) AS u (user_id)
         ORDER BY u.user_id
         ON CONFLICT DO NOTHING",
        slot.as_str(),
        &users,
        day as jiff_sqlx::Date
    )
    .execute(&mut *conn)
    .await?;
    let counted = sqlx::query!(
        "SELECT user_id, sent, received FROM gambling_transfers
         WHERE slot = $1 AND user_id = ANY($2) AND day = $3
         ORDER BY user_id
         FOR UPDATE",
        slot.as_str(),
        &users,
        day as jiff_sqlx::Date
    )
    .fetch_all(&mut *conn)
    .await?;

    let sent =
        counted.iter().find(|row| row.user_id == sender).map_or(0, |row| row.sent);
    let received = counted
        .iter()
        .find(|row| row.user_id == recipient)
        .map_or(0, |row| row.received);

    let wallets = sqlx::query!(
        r#"SELECT
            COALESCE((SELECT coins FROM gambling WHERE slot = $1 AND user_id = $2), 0) AS "sender!",
            COALESCE((SELECT coins FROM gambling WHERE slot = $1 AND user_id = $3), 0) AS "recipient!",
            COALESCE((SELECT prestige FROM gambling_mine WHERE slot = $1 AND user_id = $2), 0) AS "prestige!""#,
        slot.as_str(),
        sender,
        recipient
    )
    .fetch_one(&mut *conn)
    .await?;

    let floor = START_AMOUNT
        .saturating_mul(10)
        .saturating_mul(wallets.prestige.saturating_add(1));
    let cap = floor.max(wallets.sender.min(wallets.recipient) / 10);

    if sent.saturating_add(amount) > cap {
        return Err(GamblingError::SendLimit {
            left: cap.saturating_sub(sent).max(0),
            resets: tomorrow(Some(now))?,
        });
    }
    if received.saturating_add(amount) > cap {
        return Err(GamblingError::ReceiveLimit {
            left: cap.saturating_sub(received).max(0),
            resets: tomorrow(Some(now))?,
        });
    }

    sqlx::query!(
        "UPDATE gambling_transfers
         SET sent = sent + CASE WHEN user_id = $2 THEN $4::bigint ELSE 0 END,
             received = received + CASE WHEN user_id = $3 THEN $4::bigint ELSE 0 END
         WHERE slot = $1 AND user_id IN ($2, $3) AND day = $5",
        slot.as_str(),
        sender,
        recipient,
        amount,
        day as jiff_sqlx::Date
    )
    .execute(conn)
    .await?;

    Ok(())
}
