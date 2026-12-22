use async_trait::async_trait;
use contracts::{ContractError, LevelUp, LevelUpListener};
use sqlx::PgConnection;
use zayden_core::as_i64;

use crate::{GamblingManager, level_up_reward, members};

pub struct CoinReward;

#[async_trait]
impl LevelUpListener for CoinReward {
    async fn on_level_up(
        &self,
        conn: &mut PgConnection,
        ev: &LevelUp,
    ) -> Result<(), ContractError> {
        if let Some(guild) = ev.guild {
            members::seen(conn, ev.slot, guild, &[as_i64(ev.user.get())]).await?;
            return Ok(());
        }

        let reward = level_up_reward(i64::from(ev.level));

        if reward > 0 {
            GamblingManager::add_coins(conn, ev.slot, ev.user, reward).await?;
        }

        Ok(())
    }
}
