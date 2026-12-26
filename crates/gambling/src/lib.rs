use std::collections::HashMap;
use std::sync::OnceLock;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serenity::all::EmojiId;
use zayden_core::EmojiCache;

mod board;
pub mod close;
pub mod commands;
pub mod common;
pub mod components;
mod discord;
pub mod error;
pub mod events;
pub mod games;
pub mod goals;
mod level_reward;
pub mod members;
pub mod models;
pub mod section;
pub mod stamina;
pub mod transfer;
pub mod turn;
pub mod utils;
mod wallet;
mod worker;

pub use board::{GamblingBoards, HIGHERLOWER};
pub use close::{LottoDraw, WeeklyGems};
pub use commands::Commands;
pub use commands::craft::{CraftCommit, CraftDelta, CraftManager, CraftRow};
pub use commands::dig::{DigCommit, DigDelta, DigRow};
pub use commands::prestige::{PrestigeManager, PrestigeRow, miner_cap_without};
pub use commands::work::{WorkCommit, WorkDelta};
pub use common::{
    MineCommit,
    PurchaseCommit,
    SHOP_ITEMS,
    SaleCommit,
    SaleDelta,
    ShopCurrency,
    ShopDelta,
    ShopItem,
    ShopItems,
    ShopManager,
    ShopPage,
    ShopRow,
    shop,
};
pub use discord::GamblingModule;
pub use error::{GamblingError, Result};
pub use games::{LottoManager, LottoRow, jackpot, select_winners};
pub use goals::{Advance, Draw, GoalNotice, GoalsActivity, GoalsManager};
pub use level_reward::CoinReward;
pub use models::{
    AppliedEffect,
    Coins,
    EffectsManager,
    EffectsRow,
    GamblingEffect,
    GamblingGoalsRow,
    GamblingItem,
    GamblingItems,
    GamblingManager,
    GameCommit,
    GameDelta,
    GameRow,
    Gems,
    ItemInventory,
    MAX_SCALING_PRESTIGE,
    MaxBet,
    MaxValues,
    MineHourly,
    MinePayout,
    Mining,
    PayoutResult,
    Prestige,
    Stamina,
    out_of_stamina,
};
pub use section::GamblingSection;
pub use stamina::{StaminaCron, StaminaManager};
pub use turn::Turn;
pub use wallet::GamblingWallet;
pub use worker::GamblingWorker;

const START_AMOUNT: i64 = 1000;
const GEM: char = '💎';

#[must_use]
pub const fn level_up_reward(level: i64) -> i64 {
    const PER_LEVEL: i64 = 100;

    if level <= 0 {
        return 0;
    }

    level.saturating_mul(PER_LEVEL)
}

pub static CARD_DECK: OnceLock<Vec<EmojiId>> = OnceLock::new();

pub fn card_deck(emojis: &EmojiCache) -> Result<Vec<EmojiId>> {
    const SUITS: [&str; 4] = ["clubs", "diamonds", "hearts", "spades"];
    const VALUES: [&str; 13] =
        ["A", "02", "03", "04", "05", "06", "07", "08", "09", "10", "J", "Q", "K"];

    SUITS
        .iter()
        .flat_map(|suit| VALUES.iter().map(move |value| format!("{suit}_{value}")))
        .map(|name| {
            emojis.emoji(&name).map_err(|n| {
                GamblingError::Internal(format!("card emoji '{n}' not in cache"))
            })
        })
        .collect()
}

pub static CARD_TO_NUM: OnceLock<HashMap<EmojiId, u8>> = OnceLock::new();

pub fn card_to_num(emojis: &EmojiCache) -> Result<HashMap<EmojiId, u8>> {
    let deck = if let Some(deck) = CARD_DECK.get() {
        deck
    } else {
        let new_deck = card_deck(emojis)?;
        let _ = CARD_DECK.set(new_deck);
        CARD_DECK.get().ok_or_else(|| {
            GamblingError::Internal("CARD_DECK initialisation failed".to_string())
        })?
    };
    Ok(deck.iter().copied().zip((1u8..=13).cycle().take(52)).collect())
}

pub fn tomorrow(now: Option<Timestamp>) -> Result<i64> {
    let ts = now
        .unwrap_or_else(Timestamp::now)
        .to_zoned_datetime(TimeZone::UTC)
        .date()
        .tomorrow()
        .map_err(|e| GamblingError::Internal(format!("date overflow: {e}")))?
        .at(0, 0, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .map_err(|e| {
            GamblingError::Internal(format!("timezone mapping failed: {e}"))
        })?
        .timestamp()
        .as_second();

    Ok(ts)
}
