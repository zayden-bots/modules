use async_trait::async_trait;
use jiff::civil::Date;
use serenity::all::UserId;
use sqlx::PgConnection;
use zayden_app::applications::Slot;

use crate::{BoardPeriod, ContractError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClosedPeriod {
    pub slot: Slot,
    pub period: BoardPeriod,
    /// The first day of the period.
    pub start: Date,
    /// False for a missed period paid late, with a newer one also due.
    pub latest: bool,
    pub bot: UserId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultLine {
    pub user: UserId,
    /// The score or the amount won; kept in `podium_results`.
    pub value: i64,
    pub text: String,
}

/// What to announce, best place first; members are shown by name and never pinged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Results {
    pub title: String,
    pub lines: Vec<ResultLine>,
    pub note: Option<String>,
}

/// A payout at the end of every week or month, once per slot.
#[async_trait]
pub trait PeriodClose: Send + Sync {
    /// Names the payout in `period_claims` and `board_posts`; never change it.
    fn key(&self) -> &'static str;

    fn period(&self) -> BoardPeriod;

    /// Runs in the transaction that claims the period, so it pays exactly once.
    /// Database work only.
    async fn close(
        &self,
        conn: &mut PgConnection,
        period: &ClosedPeriod,
    ) -> Result<Option<Results>, ContractError>;
}
