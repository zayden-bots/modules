use async_trait::async_trait;
use serenity::all::UserId;
use sqlx::PgConnection;
use zayden_app::applications::Slot;

use crate::ContractError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    CountingSave,
    LevelUp,
}

/// One wallet per `(slot, user)`, shared by every guild the slot serves.
#[async_trait]
pub trait Wallet: Send + Sync {
    /// `0` when the user has no wallet row yet.
    async fn balance(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
    ) -> Result<i64, ContractError>;

    async fn credit(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        amount: i64,
        reason: Reason,
    ) -> Result<(), ContractError>;

    /// `Ok(false)` when the balance is short; nothing is written.
    async fn debit(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        amount: i64,
        reason: Reason,
    ) -> Result<bool, ContractError>;
}
