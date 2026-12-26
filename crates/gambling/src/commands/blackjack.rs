use rand::rng;
use rand::seq::SliceRandom;
use serenity::all::{
    Colour,
    CommandInteraction,
    CommandOptionType,
    Context,
    CreateActionRow,
    CreateCommandOption,
    CreateComponent,
    CreateContainer,
    CreateContainerComponent,
    EditInteractionResponse,
    MessageFlags,
    ResolvedOption,
};
use sqlx::PgPool;
use tokio::sync::RwLock;
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, RuntimeState, sole_option};

use super::Commands;
use crate::events::Dispatch;
use crate::games::blackjack::{
    GameDetails,
    Player,
    double_button,
    game_end_blackjack,
    game_end_draw,
    hit_button,
    in_play_board,
    split_button,
    stand_button,
    sum_cards,
    surrender_button,
};
use crate::models::gambling::GamblingManager;
use crate::turn::refund_unless_shown;
use crate::{
    CARD_DECK,
    EffectsManager,
    GamblingError,
    Result,
    ShopCurrency,
    card_deck,
};

impl Commands {
    pub async fn blackjack(
        ctx: &Context,
        interaction: &CommandInteraction,
        mut options: Vec<ResolvedOption<'_>>,
        pool: &PgPool,
        slot: Slot,
        caps: &Capabilities,
    ) -> Result<()> {
        interaction.defer(&ctx.http).await?;

        let bet: i64 = sole_option(&mut options)?;

        let mut tx = pool.begin().await?;

        let coins =
            GamblingManager::coins(&mut tx, slot, interaction.user().id).await?;

        tx.commit().await?;

        EffectsManager::bet_limit(
            pool,
            caps,
            slot,
            interaction.user().id,
            bet,
            coins,
        )
        .await?;
        if !GamblingManager::bet(pool, slot, interaction.user().id, bet).await? {
            return Err(GamblingError::InsufficientFunds {
                required: bet,
                currency: ShopCurrency::Coins,
            });
        }

        let emojis = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis()
        };

        let deck_ref = if let Some(d) = CARD_DECK.get() {
            d
        } else {
            let new_deck = card_deck(&emojis)?;
            let _ = CARD_DECK.set(new_deck);
            CARD_DECK.get().ok_or_else(|| {
                GamblingError::Internal("CARD_DECK init failed".to_string())
            })?
        };
        let mut card_shoe = deck_ref.clone();

        card_shoe.shuffle(&mut rng());

        let player_card1 = card_shoe.pop().ok_or_else(|| {
            GamblingError::Internal("card shoe is empty".to_string())
        })?;
        let player_card2 = card_shoe.pop().ok_or_else(|| {
            GamblingError::Internal("card shoe is empty".to_string())
        })?;
        let player_hand = vec![player_card1, player_card2];
        let player_value = sum_cards(&emojis, &player_hand)?;
        let dealer_card1 = card_shoe.pop().ok_or_else(|| {
            GamblingError::Internal("card shoe is empty".to_string())
        })?;
        let dealer_card2 = card_shoe.pop().ok_or_else(|| {
            GamblingError::Internal("card shoe is empty".to_string())
        })?;
        let dealer_hand = [dealer_card1, dealer_card2];
        let dealer_value = sum_cards(&emojis, &dealer_hand)?;

        let game = GameDetails::new(bet, player_hand, dealer_hand[0]);

        let dispatch = Dispatch::new(
            &ctx.http,
            pool,
            slot,
            &emojis,
            caps,
            interaction.guild_id,
        );
        let player = Player {
            user_id: interaction.user().id,
            channel_id: interaction.channel_id,
        };

        if player_value == 21 && dealer_value == 21 {
            let response =
                game_end_draw(&dispatch, player, game, &dealer_hand).await?;

            interaction.edit_response(&ctx.http, response).await?;

            return Ok(());
        } else if player_value == 21 {
            let response =
                game_end_blackjack(&dispatch, player, game, &dealer_hand).await?;

            interaction.edit_response(&ctx.http, response).await?;

            return Ok(());
        }

        let cannot_stake_again = coins < bet * 2;

        let action_row =
            CreateContainerComponent::ActionRow(CreateActionRow::buttons(vec![
                hit_button(),
                stand_button(),
                double_button().disabled(cannot_stake_again),
                split_button()
                    .disabled(cannot_stake_again || !game.can_split(&emojis)?),
                surrender_button(),
            ]));

        let mut components = in_play_board(&emojis, &game)?;
        components.push(action_row);

        let container = CreateComponent::Container(
            CreateContainer::new(components).accent_colour(Colour::TEAL),
        );

        let shown = interaction
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .flags(MessageFlags::IS_COMPONENTS_V2)
                    .components(vec![container]),
            )
            .await;

        refund_unless_shown(pool, slot, interaction.user().id, bet, shown).await
    }

    pub fn register_blackjack<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "blackjack",
            "Play a game of blackjack",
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
