use std::fmt::Display;
use std::str::FromStr;

use serenity::all::{
    CommandInteraction,
    CommandOptionType,
    Context,
    CreateCommandOption,
    EditInteractionResponse,
    ResolvedOption,
    ResolvedValue,
};
use sqlx::PgPool;
use tokio::sync::RwLock;
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, RuntimeState, parse_options};

use super::Commands;
use crate::events::{Dispatch, Event, GameEvent};
use crate::utils::{Emoji, GameEmbed, GameResult};
use crate::{Coins, EffectsManager, GamblingError, GameDelta, GameRow, Result};

pub const WIN_MULTIPLIER: i64 = 2;
pub const JACKPOT_MULTIPLIER: i64 = 1000;
pub const JACKPOT_ODDS: u32 = 25_000;

impl Commands {
    pub async fn coinflip(
        ctx: &Context,
        interaction: &CommandInteraction,
        options: Vec<ResolvedOption<'_>>,
        pool: &PgPool,
        slot: Slot,
        caps: &Capabilities,
    ) -> Result<()> {
        interaction.defer(&ctx.http).await?;

        let mut options = parse_options(options);

        let Some(ResolvedValue::String(prediction)) = options.remove("prediction")
        else {
            return Err(GamblingError::InvalidPrediction);
        };
        let prediction = prediction
            .parse::<CoinSide>()
            .map_err(|()| GamblingError::InvalidPrediction)?;

        let Some(ResolvedValue::Integer(bet)) = options.remove("bet") else {
            return Err(GamblingError::InvalidAmount);
        };

        let row = GameRow::get(pool, slot, interaction.user().id)
            .await?
            .unwrap_or_else(|| GameRow::new(interaction.user().id));

        EffectsManager::bet_limit(
            pool,
            caps,
            slot,
            interaction.user().id,
            bet,
            row.coins(),
        )
        .await?;

        let heads = rand::random_bool(0.5);
        let winner = matches!(prediction, CoinSide::Heads) == heads;
        let edge = rand::random_ratio(1, JACKPOT_ODDS);

        let mut payout = match (winner, edge) {
            (true, true) => bet * JACKPOT_MULTIPLIER,
            (true, false) => bet * WIN_MULTIPLIER,
            _ => 0,
        };

        let emojis = {
            let data = ctx.data::<RwLock<RuntimeState>>();
            let data = data.read().await;
            data.emojis()
        };

        let event = Event::Game(GameEvent::new(
            "coinflip",
            interaction.user().id,
            bet,
            payout,
            winner,
        ));

        let mut tx = pool.begin().await?;
        let payout_result = EffectsManager::payout(
            &mut tx,
            slot,
            interaction.user().id,
            "coinflip",
            bet,
            payout,
            Some(winner),
        )
        .await;
        payout = payout_result.payout;

        let coins = Dispatch::new(
            &ctx.http,
            pool,
            slot,
            &emojis,
            caps,
            interaction.guild_id,
        )
        .settle_tx(
            tx,
            interaction.channel_id,
            &GameDelta::coins(payout - bet),
            &event,
        )
        .await?;

        let (coin, title) = if edge {
            (prediction, "Coin Flip - EDGE ROLL!")
        } else if winner {
            (prediction, "Coin Flip - You Won!")
        } else {
            (prediction.opposite(), "Coin Flip - You Lost!")
        };

        let embed = GameEmbed {
            title,
            prediction: prediction.into(),
            outcome_text: "Coin landed on",
            outcome: coin.into(),
            bet,
            payout,
            coins,
            effects: &payout_result.effects,
        }
        .build(&emojis)?;

        interaction
            .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }

    pub fn register_coinflip<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "coinflip",
            "Flip a coin!",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "prediction",
                "Choose whether you think the coin will be heads or tails",
            )
            .add_string_choice("Heads", "heads")
            .add_string_choice("Tails", "tails")
            .required(true),
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "bet",
                "The amount to bet.",
            )
            .required(true),
        )
    }
}

#[derive(Debug, Clone, Copy)]
enum CoinSide {
    Heads,
    Tails,
}

impl CoinSide {
    const fn opposite(self) -> Self {
        match self {
            Self::Heads => Self::Tails,
            Self::Tails => Self::Heads,
        }
    }
}

impl Display for CoinSide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Heads => write!(f, "Heads"),
            Self::Tails => write!(f, "Tails"),
        }
    }
}

impl FromStr for CoinSide {
    type Err = ();

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "heads" => Ok(Self::Heads),
            "tails" => Ok(Self::Tails),
            _ => Err(()),
        }
    }
}

impl From<CoinSide> for GameResult {
    fn from(value: CoinSide) -> Self {
        let emoji = match value {
            CoinSide::Heads => Emoji::Id("heads"),
            CoinSide::Tails => Emoji::Id("tails"),
        };

        Self { name: value.to_string(), emoji }
    }
}
