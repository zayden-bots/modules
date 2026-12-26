use std::cmp::Ordering;
use std::fmt::Write as _;

use serenity::all::{
    Colour,
    Component,
    ComponentInteraction,
    ContainerComponent,
    Context,
    CreateActionRow,
    CreateComponent,
    CreateContainer,
    CreateContainerComponent,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    EmojiId,
    MessageFlags,
    UserId,
};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use tokio::sync::RwLock;
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, EmojiCache, FormatNum, RuntimeState};

use crate::events::{Dispatch, Event, GameEvent};
use crate::games::blackjack::{
    GameDetails,
    HandOutcome,
    SettledHand,
    card_values,
    double_button,
    final_board,
    hit_button,
    in_play_board,
    split_button,
    stand_button,
    sum_cards,
    surrender_button,
};
use crate::turn::{ignore_press, show_move};
use crate::utils::effects_summary;
use crate::{
    EffectsManager,
    GamblingError,
    GamblingManager,
    GameDelta,
    Result,
    ShopCurrency,
    Turn,
};

pub struct Blackjack;

impl Blackjack {
    pub async fn hit(
        ctx: &Context,
        interaction: &ComponentInteraction,
        pool: &PgPool,
        slot: Slot,
        caps: &Capabilities,
    ) -> Result<()> {
        let emojis = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis()
        };

        let mut game = GameDetails::from_components(&emojis, board(interaction))?;

        let Some(tx) = play(interaction, pool, slot, &game).await? else {
            return ignore_press(&ctx.http, interaction).await;
        };

        game.add_card()?;

        if game.player_value(&emojis)? > 21 && !game.advance_hand() {
            let dispatch = Dispatch::new(
                &ctx.http,
                pool,
                slot,
                &emojis,
                caps,
                interaction.guild_id,
            );
            return game_end(ctx, interaction, &dispatch, tx, game).await;
        }

        continue_round(ctx, interaction, &emojis, tx, &game).await
    }

    pub async fn stand(
        ctx: &Context,
        interaction: &ComponentInteraction,
        pool: &PgPool,
        slot: Slot,
        caps: &Capabilities,
    ) -> Result<()> {
        let emojis = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis()
        };

        let mut game = GameDetails::from_components(&emojis, board(interaction))?;

        let Some(tx) = play(interaction, pool, slot, &game).await? else {
            return ignore_press(&ctx.http, interaction).await;
        };

        if game.advance_hand() {
            return continue_round(ctx, interaction, &emojis, tx, &game).await;
        }

        let dispatch = Dispatch::new(
            &ctx.http,
            pool,
            slot,
            &emojis,
            caps,
            interaction.guild_id,
        );
        game_end(ctx, interaction, &dispatch, tx, game).await
    }

    pub async fn double(
        ctx: &Context,
        interaction: &ComponentInteraction,
        pool: &PgPool,
        slot: Slot,
        caps: &Capabilities,
    ) -> Result<()> {
        let emojis = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis()
        };

        let mut game = GameDetails::from_components(&emojis, board(interaction))?;

        let Some(mut tx) = play(interaction, pool, slot, &game).await? else {
            return ignore_press(&ctx.http, interaction).await;
        };

        stake_again(&mut tx, slot, interaction.user().id, game.bet()).await?;

        game.double_down()?;

        if game.advance_hand() {
            return continue_round(ctx, interaction, &emojis, tx, &game).await;
        }

        let dispatch = Dispatch::new(
            &ctx.http,
            pool,
            slot,
            &emojis,
            caps,
            interaction.guild_id,
        );
        game_end(ctx, interaction, &dispatch, tx, game).await
    }

    pub async fn split(
        ctx: &Context,
        interaction: &ComponentInteraction,
        pool: &PgPool,
        slot: Slot,
    ) -> Result<()> {
        let emojis = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis()
        };

        let mut game = GameDetails::from_components(&emojis, board(interaction))?;

        if !game.can_split(&emojis)? {
            return Err(GamblingError::Internal(
                "hand cannot be split - component state is stale".to_string(),
            ));
        }

        let Some(mut tx) = play(interaction, pool, slot, &game).await? else {
            return ignore_press(&ctx.http, interaction).await;
        };

        stake_again(&mut tx, slot, interaction.user().id, game.bet()).await?;

        game.split()?;

        continue_round(ctx, interaction, &emojis, tx, &game).await
    }

    pub async fn surrender(
        ctx: &Context,
        interaction: &ComponentInteraction,
        pool: &PgPool,
        slot: Slot,
        caps: &Capabilities,
    ) -> Result<()> {
        let emojis = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis()
        };

        let mut game = GameDetails::from_components(&emojis, board(interaction))?;

        let player_value = game.player_value(&emojis)?;

        let bet = game.bet();
        let payout = bet / 2;
        let event = Event::Game(GameEvent::new(
            "blackjack",
            interaction.user().id,
            bet,
            payout,
            false,
        ));

        let Some(mut tx) = play(interaction, pool, slot, &game).await? else {
            return ignore_press(&ctx.http, interaction).await;
        };

        let payout_result = EffectsManager::payout(
            &mut tx,
            slot,
            interaction.user().id,
            "blackjack",
            bet,
            payout,
            Some(false),
        )
        .await;
        let payout = payout_result.payout;

        // The bet was taken when the game began.
        let coins = Dispatch::new(
            &ctx.http,
            pool,
            slot,
            &emojis,
            caps,
            interaction.guild_id,
        )
        .settle_tx(tx, interaction.channel_id, &GameDelta::coins(payout), &event)
        .await?;

        let coin = emojis.emoji("heads").map_err(|n| {
            GamblingError::Internal(format!("emoji '{n}' not in cache"))
        })?;

        let mut dealer_hand = vec![game.dealer_card()];
        dealer_hand.push(game.next_card()?);
        let dealer_value = sum_cards(&emojis, &dealer_hand)?;

        let board = final_board(
            "Surrender!",
            &format!("Your bet: {} <:coin:{coin}>", game.bet().format()),
            &[SettledHand {
                cards: game.player_hand_str(&emojis)?,
                value: player_value,
                outcome: HandOutcome::Lost,
            }],
            (&hand_str(&emojis, &dealer_hand)?, dealer_value),
            &format!(
                "You surrender!\n\nLost: {} <:coin:{coin}>\nYour coins: {} <:coin:{coin}>{}",
                (payout - game.bet()).format(),
                coins.format(),
                effects_summary(&emojis, &payout_result.effects),
            ),
        );

        update(ctx, interaction, board, Colour::RED).await
    }
}

async fn play(
    interaction: &ComponentInteraction,
    pool: &PgPool,
    slot: Slot,
    game: &GameDetails,
) -> Result<Option<Transaction<'static, Postgres>>> {
    Ok(Turn::of(interaction, game.turn())?.play(pool, slot).await?)
}

async fn stake_again(
    conn: &mut PgConnection,
    slot: Slot,
    user: UserId,
    bet: i64,
) -> Result<()> {
    if GamblingManager::take_coins(conn, slot, user, bet).await? {
        Ok(())
    } else {
        Err(GamblingError::InsufficientFunds {
            required: bet,
            currency: ShopCurrency::Coins,
        })
    }
}

fn hand_str(emojis: &EmojiCache, hand: &[EmojiId]) -> Result<String> {
    let card_to_num = card_values(emojis)?;

    let mut s = String::new();
    for id in hand {
        let num = card_to_num.get(id).ok_or_else(|| {
            GamblingError::Internal("card ID not in CARD_VALUES".to_string())
        })?;
        let _ = write!(s, "<:{num}:{id}> ");
    }

    Ok(s)
}

async fn update(
    ctx: &Context,
    interaction: &ComponentInteraction,
    components: Vec<CreateContainerComponent<'_>>,
    colour: Colour,
) -> Result<()> {
    interaction
        .create_response(
            &ctx.http,
            CreateInteractionResponse::UpdateMessage(
                CreateInteractionResponseMessage::new()
                    .flags(MessageFlags::IS_COMPONENTS_V2)
                    .components(vec![CreateComponent::Container(
                        CreateContainer::new(components).accent_colour(colour),
                    )]),
            ),
        )
        .await?;

    Ok(())
}

fn board(interaction: &ComponentInteraction) -> &[ContainerComponent] {
    let Some(Component::Container(container)) =
        interaction.message.as_ref().components.first()
    else {
        return &[];
    };

    &container.components
}

async fn continue_round(
    ctx: &Context,
    interaction: &ComponentInteraction,
    emojis: &EmojiCache,
    tx: Transaction<'_, Postgres>,
    game: &GameDetails,
) -> Result<()> {
    let first_action = game.player_hand().len() == 2;

    let action_row =
        CreateContainerComponent::ActionRow(CreateActionRow::buttons(vec![
            hit_button(),
            stand_button(),
            split_button().disabled(!game.can_split(emojis)?),
            double_button().disabled(!first_action),
            surrender_button().disabled(!first_action || game.is_split()),
        ]));

    let mut components = in_play_board(emojis, game)?;
    components.push(action_row);

    let container = CreateComponent::Container(
        CreateContainer::new(components).accent_colour(Colour::TEAL),
    );

    let position = CreateInteractionResponseMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![container]);

    show_move(&ctx.http, interaction, tx, position).await
}

async fn game_end(
    ctx: &Context,
    interaction: &ComponentInteraction,
    dispatch: &Dispatch<'_>,
    mut tx: Transaction<'_, Postgres>,
    mut game: GameDetails,
) -> Result<()> {
    let emojis = dispatch.emojis;

    let hand_values = (0..game.hands().len())
        .map(|index| game.hand_value(emojis, index))
        .collect::<Result<Vec<_>>>()?;

    let all_bust = hand_values.iter().all(|&value| value > 21);

    let mut dealer_hand = vec![game.dealer_card()];
    if all_bust {
        dealer_hand.push(game.next_card()?);
    } else {
        while sum_cards(emojis, &dealer_hand)? < 17 {
            dealer_hand.push(game.next_card()?);
        }
    }

    let dealer_value = sum_cards(emojis, &dealer_hand)?;

    let total_bet = game.total_bet();

    let outcomes = hand_values
        .iter()
        .map(|&value| HandOutcome::settle(value, dealer_value))
        .collect::<Vec<_>>();

    let payout = game.payout(&outcomes);

    let win = match payout.cmp(&total_bet) {
        Ordering::Greater => Some(true),
        Ordering::Equal => None,
        Ordering::Less => Some(false),
    };

    let event = Event::Game(GameEvent::new(
        "blackjack",
        interaction.user().id,
        total_bet,
        payout,
        win == Some(true),
    ));

    let payout_result = EffectsManager::payout(
        &mut tx,
        dispatch.slot,
        interaction.user().id,
        "blackjack",
        total_bet,
        payout,
        win,
    )
    .await;
    let payout = payout_result.payout;

    // The bets were taken when they were placed.
    let coins = dispatch
        .settle_tx(tx, interaction.channel_id, &GameDelta::coins(payout), &event)
        .await?;

    let coin = emojis
        .emoji("heads")
        .map_err(|n| GamblingError::Internal(format!("emoji '{n}' not in cache")))?;

    let hands = outcomes
        .iter()
        .enumerate()
        .map(|(index, &outcome)| {
            Ok(SettledHand {
                cards: game.hand_str(emojis, index)?,
                value: hand_values.get(index).copied().unwrap_or_default(),
                outcome,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    let (title, summary, colour) = match win {
        Some(true) => (
            "You Won!",
            format!(
                "Profit: {} <:coin:{coin}>\nYour coins: {} <:coin:{coin}>{}",
                (payout - total_bet).format(),
                coins.format(),
                effects_summary(emojis, &payout_result.effects)
            ),
            Colour::DARK_GREEN,
        ),
        Some(false) => (
            "You Lost!",
            format!(
                "Dealer wins!\n\nLost: {} <:coin:{coin}>\nYour coins: {} <:coin:{coin}>{}",
                (payout - total_bet).format(),
                coins.format(),
                effects_summary(emojis, &payout_result.effects)
            ),
            Colour::RED,
        ),
        None => (
            "Draw!",
            format!(
                "Draw! Have your money back.\n\nYour coins: {} <:coin:{coin}>",
                coins.format()
            ),
            Colour::DARKER_GREY,
        ),
    };

    let board = final_board(
        title,
        &format!("Your bet: {} <:coin:{coin}>", total_bet.format()),
        &hands,
        (&hand_str(emojis, &dealer_hand)?, dealer_value),
        &summary,
    );

    update(ctx, interaction, board, colour).await
}
