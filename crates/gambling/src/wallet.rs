use async_trait::async_trait;
use contracts::{ContractError, Reason, Wallet};
use serenity::all::UserId;
use sqlx::PgConnection;
use zayden_app::applications::Slot;
use zayden_core::as_i64;

use crate::GamblingManager;

pub struct GamblingWallet;

#[async_trait]
impl Wallet for GamblingWallet {
    async fn balance(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
    ) -> Result<i64, ContractError> {
        let coins = sqlx::query_file_scalar!(
            "sql/GamblingManager/coins.sql",
            slot.as_str(),
            as_i64(user.get())
        )
        .fetch_optional(conn)
        .await?;

        Ok(coins.unwrap_or(0))
    }

    async fn credit(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        amount: i64,
        _reason: Reason,
    ) -> Result<(), ContractError> {
        if amount <= 0 {
            return Err(ContractError::InvalidAmount(amount));
        }

        GamblingManager::add_coins(conn, slot, user, amount).await?;

        Ok(())
    }

    async fn debit(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        amount: i64,
        _reason: Reason,
    ) -> Result<bool, ContractError> {
        if amount <= 0 {
            return Err(ContractError::InvalidAmount(amount));
        }

        Ok(GamblingManager::take_coins(conn, slot, user, amount).await?)
    }
}
