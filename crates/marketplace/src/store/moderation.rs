use std::collections::BTreeMap;

use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::reputation::Member;
use zayden_app::restrictions::{self, Action};

use super::listings::{CloseReason, Listing, close_all};
use super::stored;
use super::trades::{Trade, TradeStatus, settle, trade};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Enforced {
    pub closed: Vec<Listing>,
    pub voided: Vec<Trade>,
}

pub async fn enforce(
    conn: &mut PgConnection,
    member: Member,
) -> sqlx::Result<Enforced> {
    // All in one order, so two moderators can't wait for each other.
    let locked = sqlx::query_scalar!(
        "SELECT id FROM market_listings l
         WHERE guild_id = $1 AND slot = $2 AND (
             (owner_id = $3 AND status <> 'closed')
             OR EXISTS (
                 SELECT 1 FROM market_trades t
                 WHERE t.listing_id = l.id AND t.status = 'waiting'
                     AND $3 IN (t.owner_id, t.partner_id)))
         ORDER BY id
         FOR UPDATE",
        member.guild,
        member.slot.as_str(),
        member.user
    )
    .fetch_all(&mut *conn)
    .await?;

    // A trade named since then waits for the sweep, because its listing isn't
    // locked.
    let waiting = sqlx::query_scalar!(
        "SELECT id FROM market_trades
         WHERE listing_id = ANY($1) AND status = 'waiting'
             AND $2 IN (owner_id, partner_id)
         ORDER BY id",
        &locked,
        member.user
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut voided = Vec::new();
    for id in waiting {
        if let Some(trade) = trade(&mut *conn, id).await? {
            voided.extend(settle(&mut *conn, trade, TradeStatus::Void).await?);
        }
    }

    let closed = close_all(conn, member, CloseReason::Moderator).await?;
    Ok(Enforced { closed, voided })
}

pub async fn restricted(pool: &PgPool) -> sqlx::Result<Vec<Member>> {
    let rows = sqlx::query!(
        r#"SELECT guild_id AS "guild!", slot AS "slot!", owner_id AS "user!"
           FROM market_listings WHERE status <> 'closed'
           UNION
           SELECT t.guild_id, t.slot, side.user_id
           FROM market_trades t
           CROSS JOIN LATERAL (VALUES (t.owner_id), (t.partner_id)) AS side (user_id)
           WHERE t.status = 'waiting'"#
    )
    .fetch_all(pool)
    .await?;

    let mut active: BTreeMap<i64, Vec<(String, i64)>> = BTreeMap::new();
    for row in rows {
        active.entry(row.guild).or_default().push((row.slot, row.user));
    }
    let mut found = Vec::new();
    for (guild, members) in active {
        let users: Vec<i64> = members.iter().map(|(_, user)| *user).collect();
        let blocked =
            restrictions::among(pool, guild, &users, Action::Trade).await?;
        for (slot, user) in members {
            if blocked.contains(&user) {
                let slot = stored(slot.parse::<Slot>().ok(), "slot")?;
                found.push(Member { guild, slot, user });
            }
        }
    }
    Ok(found)
}
