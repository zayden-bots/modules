use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use contracts::{LevelUpListener, Wallet};
use zayden_core::{
    CapabilityBuilder,
    Cooldown,
    CooldownScope,
    CronResult,
    Identity,
    Module,
    OverlapError,
    RegistryBuilder,
};

pub(crate) const GAME_COOLDOWN: Cooldown =
    Cooldown::new(Duration::from_secs(5), CooldownScope::User)
        .shared("gambling:games")
        .with_message("You are on a game cooldown.");

mod blackjack;
mod coinflip;
mod craft;
mod daily;
mod dig;
mod gift;
mod goals;
mod higher_lower;
mod inventory;
mod leaderboard;
mod lotto;
mod mine;
mod prestige;
mod profile;
mod roll;
mod rps;
mod send;
mod shop;
mod tictactoe;
mod work;

use blackjack::Blackjack;
use coinflip::Coinflip;
use craft::Craft;
use daily::Daily;
use dig::Dig;
use gift::Gift;
use goals::Goals;
use higher_lower::HigherLower;
use inventory::Inventory;
use leaderboard::Leaderboard;
use lotto::Lotto;
use mine::Mine;
use prestige::Prestige;
use profile::Profile;
use roll::Roll;
use rps::RockPaperScissors;
use send::SendCmd;
use shop::Shop;
use tictactoe::TicTacToe;
use work::Work;

use crate::{CoinReward, GamblingWallet};

pub struct GamblingModule;

#[async_trait]
impl Module for GamblingModule {
    fn id(&self) -> &'static str {
        "gambling"
    }

    fn entity_jobs(&self, me: Identity) -> Vec<CronResult> {
        if me.is_primary() {
            vec![
                crate::Lotto::cron_job(me.slot),
                crate::HigherLower::cron_job(me.slot),
            ]
        } else {
            Vec::new()
        }
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        let wallet: Arc<dyn Wallet> = Arc::new(GamblingWallet);
        let listener: Arc<dyn LevelUpListener> = Arc::new(CoinReward);

        caps.offer("gambling", wallet);
        caps.offer("gambling", listener);
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_command(Blackjack)
            .add_component(Blackjack)?
            .add_command(Coinflip)
            .add_command(Craft)
            .add_command(Daily)
            .add_command(Dig)
            .add_command(Gift)
            .add_command(Goals)
            .add_command(HigherLower)
            .add_component(HigherLower)?
            .add_command(Inventory)
            .add_command(Leaderboard)
            .add_component(Leaderboard)?
            .add_command(Lotto)
            .add_command(Mine)
            .add_command(Prestige)
            .add_component(Prestige)?
            .add_command(Profile)
            .add_command(Roll)
            .add_command(RockPaperScissors)
            .add_command(SendCmd)
            .add_command(Shop)
            .add_component(Shop)?
            .add_command(TicTacToe)
            .add_component(TicTacToe)?
            .add_command(Work);

        Ok(())
    }
}
