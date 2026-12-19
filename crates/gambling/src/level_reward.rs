use async_trait::async_trait;
use contracts::{ContractError, LevelUp, LevelUpListener};
use sqlx::PgConnection;

use crate::{GamblingManager, level_up_reward};

pub struct CoinReward;

#[async_trait]
impl LevelUpListener for CoinReward {
    async fn on_level_up(
        &self,
        conn: &mut PgConnection,
        ev: &LevelUp,
    ) -> Result<(), ContractError> {
        if ev.guild.is_some() {
            return Ok(());
        }

        let reward = level_up_reward(i64::from(ev.level));

        if reward > 0 {
            GamblingManager::add_coins(conn, ev.slot, ev.user, reward).await?;
        }

        Ok(())
    }
}
