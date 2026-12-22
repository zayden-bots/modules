use bigdecimal::ToPrimitive;
use rand::distr::weighted::WeightedIndex;
use rand::rng;
use rand_distr::Distribution;
use serenity::all::UserId;
use sqlx::postgres::PgQueryResult;
use sqlx::{FromRow, PgConnection};
use zayden_app::applications::Slot;
use zayden_core::{as_i64, as_u64};

use crate::shop::LOTTO_TICKET;
use crate::{Coins, GamblingError};

pub struct LottoManager;

impl LottoManager {
    pub async fn row(
        conn: &mut PgConnection,
        slot: Slot,
        id: UserId,
    ) -> sqlx::Result<Option<LottoRow>> {
        sqlx::query_file_as!(
            LottoRow,
            "sql/LottoManager/row.sql",
            slot.as_str(),
            as_i64(id.get()),
            LOTTO_TICKET.id
        )
        .fetch_optional(conn)
        .await
    }

    /// Locks the ticket rows of a draw: accounts up to `newest`, and the bot. The
    /// wallets go first, because buying a ticket takes them in that order.
    pub async fn rows(
        conn: &mut PgConnection,
        slot: Slot,
        newest: i64,
        bot: UserId,
    ) -> sqlx::Result<Vec<LottoRow>> {
        sqlx::query_file!(
            "sql/LottoManager/lock_wallets.sql",
            slot.as_str(),
            LOTTO_TICKET.id
        )
        .fetch_all(&mut *conn)
        .await?;

        sqlx::query_file_as!(
            LottoRow,
            "sql/LottoManager/rows.sql",
            slot.as_str(),
            LOTTO_TICKET.id,
            newest,
            as_i64(bot.get())
        )
        .fetch_all(conn)
        .await
    }

    /// Counts the tickets of the same rows as `rows`.
    pub async fn total_tickets(
        conn: &mut PgConnection,
        slot: Slot,
        newest: i64,
        bot: UserId,
    ) -> sqlx::Result<i64> {
        sqlx::query_file_scalar!(
            "sql/LottoManager/total_tickets.sql",
            slot.as_str(),
            LOTTO_TICKET.id,
            newest,
            as_i64(bot.get())
        )
        .fetch_one(conn)
        .await
        .map(Option::unwrap_or_default)
        .map(|x| x.to_i64().unwrap_or_default())
    }

    pub async fn delete_tickets(
        conn: &mut PgConnection,
        slot: Slot,
        users: &[i64],
    ) -> sqlx::Result<PgQueryResult> {
        sqlx::query_file!(
            "sql/LottoManager/delete_tickets.sql",
            slot.as_str(),
            LOTTO_TICKET.id,
            users
        )
        .execute(conn)
        .await
    }
}

#[derive(FromRow)]
pub struct LottoRow {
    pub user_id: i64,
    pub coins: i64,
    pub quantity: Option<i64>,
}

impl LottoRow {
    #[must_use]
    pub const fn new(id: UserId) -> Self {
        Self { user_id: as_i64(id.get()), coins: 0, quantity: Some(0) }
    }

    const fn user_id(&self) -> UserId {
        UserId::new(as_u64(self.user_id))
    }

    #[must_use]
    pub fn quantity(&self) -> i64 {
        self.quantity.unwrap_or(0)
    }
}

impl Coins for LottoRow {
    fn coins(&self) -> i64 {
        self.coins
    }

    fn coins_mut(&mut self) -> &mut i64 {
        &mut self.coins
    }
}

#[inline]
#[must_use]
pub fn jackpot(tickets: i64) -> i64 {
    tickets.saturating_mul(LOTTO_TICKET.coin_cost().unwrap_or(0)).max(1_000_000)
}

pub fn select_winners(
    mut rows: Vec<LottoRow>,
    prize_share: &[i64],
    jackpot: i64,
) -> Result<Vec<(UserId, i64)>, GamblingError> {
    let mut dist =
        WeightedIndex::new(rows.iter().map(LottoRow::quantity)).map_err(|e| {
            GamblingError::Internal(format!("WeightedIndex creation failed: {e}"))
        })?;

    let mut rng = rng();
    let mut winners = Vec::with_capacity(prize_share.len());
    for (i, &share) in prize_share.iter().enumerate() {
        let index = dist.sample(&mut rng);
        let winner = rows.remove(index);

        if i + 1 < prize_share.len() {
            dist = WeightedIndex::new(rows.iter().map(LottoRow::quantity)).map_err(
                |e| {
                    GamblingError::Internal(format!(
                        "WeightedIndex update failed: {e}"
                    ))
                },
            )?;
        }

        let payout = i64::try_from(i128::from(jackpot) * i128::from(share) / 100)
            .unwrap_or(i64::MAX);

        winners.push((winner.user_id(), payout));
    }

    Ok(winners)
}
