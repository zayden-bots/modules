use async_trait::async_trait;
use contracts::eligibility::newest_eligible;
use contracts::{
    BoardPeriod,
    ClosedPeriod,
    ContractError,
    PeriodClose,
    ResultLine,
    Results,
};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use jiff_sqlx::ToSqlx;
use serenity::all::UserId;
use sqlx::PgConnection;
use zayden_core::{FormatNum, as_i64, as_u64};

use crate::{
    GEM,
    GamblingError,
    GamblingManager,
    HIGHERLOWER,
    LottoManager,
    LottoRow,
    Result,
    jackpot,
    select_winners,
};

const GEM_PRIZES: [i64; 3] = [3, 2, 1];
/// Percentages of the jackpot, best place first.
const LOTTO_SHARES: [i64; 3] = [50, 30, 20];

/// When the lottery is next drawn, in Unix seconds: the start of the next week.
pub fn next_draw(now: Timestamp) -> Result<i64> {
    let start = BoardPeriod::Week
        .start(now)
        .ok_or_else(|| GamblingError::internal("lotto week has no start"))?;

    start
        .checked_add(1.week())
        .and_then(|next| next.at(0, 0, 0, 0).to_zoned_datetime(TimeZone::UTC))
        .map(|next| next.timestamp().as_second())
        .map_err(|e| GamblingError::internal(format!("date overflow: {e}")))
}

#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
)]
pub async fn pay_weekly_gems(
    conn: &mut PgConnection,
    period: &ClosedPeriod,
    now: Timestamp,
) -> std::result::Result<Option<Results>, ContractError> {
    let winners = sqlx::query!(
        "SELECT user_id, value FROM stat_values
         WHERE stat = $1 AND slot = $2 AND guild_id = 0 AND period = 'week'
           AND bucket = $3 AND value > 0 AND user_id <= $4
         ORDER BY value DESC, reached_at, user_id
         LIMIT 3",
        HIGHERLOWER.key,
        period.slot.as_str(),
        period.start.to_sqlx() as jiff_sqlx::Date,
        newest_eligible(now)
    )
    .fetch_all(&mut *conn)
    .await?;
    if winners.is_empty() {
        return Ok(None);
    }

    let mut lines = Vec::with_capacity(winners.len());
    for (winner, gems) in winners.into_iter().zip(GEM_PRIZES) {
        let user = UserId::new(as_u64(winner.user_id));
        GamblingManager::add_gems(conn, period.slot, user, gems).await?;
        lines.push(ResultLine {
            user,
            value: winner.value,
            text: format!(
                "won {gems} {GEM} with a score of {}",
                winner.value.format()
            ),
        });
    }

    Ok(Some(Results {
        title: "Weekly Higher or Lower".to_owned(),
        lines,
        note: None,
    }))
}

/// Draws the lottery; with fewer than three players every ticket is kept. Tickets
/// don't name a week, so a missed week leaves them to the latest one.
pub async fn draw_lotto(
    conn: &mut PgConnection,
    period: &ClosedPeriod,
    now: Timestamp,
) -> std::result::Result<Option<Results>, ContractError> {
    if !period.latest {
        return Ok(None);
    }

    let mut rows =
        LottoManager::rows(conn, period.slot, newest_eligible(now), period.bot)
            .await?;
    let holders: Vec<i64> = rows.iter().map(|row| row.user_id).collect();
    let tickets = rows.iter().map(LottoRow::quantity).fold(0, i64::saturating_add);

    let bot = as_i64(period.bot.get());
    rows.retain(|row| row.user_id != bot);
    if rows.len() < LOTTO_SHARES.len() {
        return Ok(None);
    }

    let jackpot = jackpot(tickets);
    let winners = select_winners(rows, &LOTTO_SHARES, jackpot)
        .map_err(|e| ContractError::Other(Box::new(e)))?;
    LottoManager::delete_tickets(conn, period.slot, &holders).await?;

    let mut lines = Vec::with_capacity(winners.len());
    for (user, payout) in winners {
        GamblingManager::add_coins(conn, period.slot, user, payout).await?;
        lines.push(ResultLine {
            user,
            value: payout,
            text: format!("won {} coins", payout.format()),
        });
    }

    Ok(Some(Results {
        title: "Lottery".to_owned(),
        lines,
        note: Some(format!(
            "{} tickets, jackpot {} coins",
            tickets.format(),
            jackpot.format()
        )),
    }))
}

pub struct WeeklyGems;

#[async_trait]
impl PeriodClose for WeeklyGems {
    fn key(&self) -> &'static str {
        "gambling.weekly_gems"
    }

    fn period(&self) -> BoardPeriod {
        BoardPeriod::Week
    }

    async fn close(
        &self,
        conn: &mut PgConnection,
        period: &ClosedPeriod,
    ) -> std::result::Result<Option<Results>, ContractError> {
        pay_weekly_gems(conn, period, Timestamp::now()).await
    }
}

pub struct LottoDraw;

#[async_trait]
impl PeriodClose for LottoDraw {
    fn key(&self) -> &'static str {
        "gambling.lotto"
    }

    fn period(&self) -> BoardPeriod {
        BoardPeriod::Week
    }

    async fn close(
        &self,
        conn: &mut PgConnection,
        period: &ClosedPeriod,
    ) -> std::result::Result<Option<Results>, ContractError> {
        draw_lotto(conn, period, Timestamp::now()).await
    }
}
