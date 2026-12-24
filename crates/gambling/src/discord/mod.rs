use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use contracts::{
    ActivitySink,
    BoardProvider,
    LevelUpListener,
    PeriodClose,
    ProfileSection,
    Wallet,
};
use serenity::all::FullEvent;
use tokio::sync::RwLock;
use zayden_core::{
    CapabilityBuilder,
    Cooldown,
    CooldownScope,
    EventCtx,
    EventKind,
    HandlerError,
    Module,
    OverlapError,
    RegistryBuilder,
    RuntimeState,
    StartCtx,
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

use crate::goals::keep_state;
use crate::members::{self, Seen};
use crate::{
    CoinReward,
    GamblingBoards,
    GamblingSection,
    GamblingWallet,
    GoalsActivity,
    LottoDraw,
    WeeklyGems,
};

pub struct GamblingModule;

#[async_trait]
impl Module for GamblingModule {
    fn id(&self) -> &'static str {
        "gambling"
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        let wallet: Arc<dyn Wallet> = Arc::new(GamblingWallet);
        let listener: Arc<dyn LevelUpListener> = Arc::new(CoinReward);

        caps.offer("gambling", wallet);
        caps.offer("gambling", listener);
        caps.offer::<dyn BoardProvider>("gambling", Arc::new(GamblingBoards));
        caps.offer::<dyn PeriodClose>("gambling", Arc::new(WeeklyGems));
        caps.offer::<dyn PeriodClose>("gambling", Arc::new(LottoDraw));
        caps.offer::<dyn ActivitySink>("gambling", Arc::new(GoalsActivity));
        caps.offer::<dyn ProfileSection>("gambling", Arc::new(GamblingSection));
    }

    fn on_start(&self, cx: &StartCtx<'_>) {
        keep_state(cx.ctx.data::<RwLock<RuntimeState>>());
    }

    fn events(&self) -> &'static [EventKind] {
        &[
            EventKind::GuildCreate,
            EventKind::GuildMemberAddition,
            EventKind::GuildMemberRemoval,
        ]
    }

    async fn on_event(
        &self,
        cx: &EventCtx<'_>,
        ev: &FullEvent,
    ) -> Result<(), HandlerError> {
        members::on_event(&cx.app.db, cx.me.slot, ev).await?;
        Ok(())
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_fragment(Seen(Blackjack))?
            .add_fragment(Seen(Coinflip))?
            .add_fragment(Seen(Roll))?
            .add_fragment(Seen(RockPaperScissors))?
            .add_fragment(Seen(HigherLower))?
            .add_fragment(Seen(TicTacToe))?
            .add_fragment(Seen(Daily))?
            .add_fragment(Seen(Work))?
            .add_fragment(Seen(Dig))?
            .add_fragment(Seen(Mine))?
            .add_fragment(Seen(Craft))?
            .add_fragment(Seen(Prestige))?
            .add_fragment(Seen(Goals))?
            .add_fragment(Seen(Gift))?
            .add_fragment(Seen(SendCmd))?
            .add_fragment(Seen(Lotto))?
            .add_fragment(Seen(Inventory))?
            .add_fragment(Seen(Profile))?
            .add_command(Shop)
            .add_component(Blackjack)?
            .add_component(HigherLower)?
            .add_component(Prestige)?
            .add_component(Shop)?
            .add_component(TicTacToe)?;

        Ok(())
    }
}
