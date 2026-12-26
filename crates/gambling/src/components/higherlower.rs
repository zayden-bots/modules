use std::collections::HashSet;

use rand::rng;
use rand::seq::SliceRandom;
use serenity::all::{
    Colour,
    ComponentInteraction,
    Context,
    CreateEmbed,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    EmojiId,
    parse_emoji,
};
use sqlx::{PgPool, Postgres, Transaction};
use tokio::sync::RwLock;
use zayden_app::applications::Slot;
use zayden_app::stats::{self, Bump};
use zayden_core::{Capabilities, EmojiCache, FormatNum, RuntimeState, as_i64};

use crate::components::HigherLowerCustomId;
use crate::events::{Dispatch, Event, GameEvent};
use crate::games::higherlower::create_embed;
use crate::turn::{ignore_press, show_move};
use crate::{
    CARD_DECK,
    GamblingError,
    GamblingManager,
    GameDelta,
    GameRow,
    HIGHERLOWER,
    Result,
    Turn,
    card_deck,
    card_to_num,
};

pub const REWARD_NUMERATOR: i64 = 28;
pub const REWARD_DENOMINATOR: i64 = 100;

struct Draw {
    prev: u8,
    next: (EmojiId, u8),
}

pub struct HigherLower {
    seq: Vec<String>,
    deck: Vec<EmojiId>,
    payout: i64,
    bet: i64,
    score: i64,
}

impl HigherLower {
    const fn win_guess(&mut self) {
        self.payout +=
            self.bet.saturating_mul(REWARD_NUMERATOR) / REWARD_DENOMINATOR;
        self.score += 1;
    }
}

impl HigherLower {
    pub async fn run_components(
        ctx: &Context,
        interaction: &ComponentInteraction,
        pool: &PgPool,
        slot: Slot,
        caps: &Capabilities,
    ) -> Result<()> {
        let guess = interaction.data.custom_id.parse::<HigherLowerCustomId>()?;

        let emojis = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis()
        };

        let mut details = Self::try_from(interaction)?;
        let turn = Turn::of(interaction, details.seq.len())?;
        let Some(mut tx) = turn.play(pool, slot).await? else {
            return ignore_press(&ctx.http, interaction).await;
        };

        let prev = details.prev()?;
        let next = if let Some(next) = details.next(&emojis)? {
            next
        } else {
            GamblingManager::add_gems(&mut tx, slot, interaction.user().id, 1)
                .await?;

            details.new_deck(&emojis)?;
            details.next(&emojis)?.ok_or_else(|| {
                GamblingError::Internal("new deck is empty after reset".to_string())
            })?
        };

        let dispatch = Dispatch::new(
            &ctx.http,
            pool,
            slot,
            &emojis,
            caps,
            interaction.guild_id,
        );

        details.guess(&dispatch, interaction, tx, guess, Draw { prev, next }).await
    }

    async fn guess(
        mut self,
        dispatch: &Dispatch<'_>,
        interaction: &ComponentInteraction,
        tx: Transaction<'_, Postgres>,
        guess: HigherLowerCustomId,
        draw: Draw,
    ) -> Result<()> {
        let Draw { prev, next } = draw;
        let (arrow, right) = match guess {
            HigherLowerCustomId::Higher => ('☝', next.1 >= prev),
            HigherLowerCustomId::Lower => ('👇', next.1 <= prev),
        };
        let card = format!("<:{}:{}>", next.1, next.0);

        self.seq.push(arrow.into());
        if !right {
            self.seq.extend(['❌'.into(), card]);
            return self.game_end(dispatch, interaction, tx).await;
        }

        self.win_guess();
        self.seq.push(card);

        let embed =
            create_embed(&self.seq.join(" "), self.payout, self.bet, self.score);
        let position = CreateInteractionResponseMessage::new().embed(embed);

        show_move(dispatch.http, interaction, tx, position).await
    }

    fn next(&mut self, emojis: &EmojiCache) -> Result<Option<(EmojiId, u8)>> {
        let Some(emoji) = self.deck.pop() else {
            return Ok(None);
        };

        let card_map = card_to_num(emojis)?;
        let num = card_map.get(&emoji).copied().ok_or_else(|| {
            GamblingError::Internal("emoji not in card_to_num map".to_string())
        })?;

        Ok(Some((emoji, num)))
    }

    fn prev(&self) -> Result<u8> {
        let last = self.seq.last().ok_or_else(|| {
            GamblingError::Internal("higher-lower seq is empty".to_string())
        })?;

        let emoji = parse_emoji(last).ok_or_else(|| {
            GamblingError::Internal(
                "last seq element is not a valid discord emoji".to_string(),
            )
        })?;

        emoji.name.parse().map_err(|_e| {
            GamblingError::Internal(
                "emoji name is not a valid card value".to_string(),
            )
        })
    }

    fn new_deck(&mut self, emojis: &EmojiCache) -> Result<()> {
        let deck_ref = if let Some(d) = CARD_DECK.get() {
            d
        } else {
            let new_deck = card_deck(emojis)?;
            let _ = CARD_DECK.set(new_deck);
            CARD_DECK.get().ok_or_else(|| {
                GamblingError::Internal("CARD_DECK init failed".to_string())
            })?
        };
        let mut deck = deck_ref.clone();
        deck.shuffle(&mut rng());
        self.deck = deck;
        Ok(())
    }

    async fn game_end(
        self,
        dispatch: &Dispatch<'_>,
        interaction: &ComponentInteraction,
        mut tx: Transaction<'_, Postgres>,
    ) -> Result<()> {
        let user = interaction.user().id;

        let colour =
            if self.payout > self.bet { Colour::DARK_GREEN } else { Colour::RED };

        // The bet was taken when the game began.
        let stored = GameRow::commit_tx(
            &mut tx,
            dispatch.slot,
            user,
            &GameDelta::coins(self.payout),
        )
        .await?
        .ok_or(GamblingError::TransactionConflict)?;
        let key = format!("higherlower:{}", interaction.id);
        stats::bump(&mut tx, dispatch.slot, None, &key, &[Bump {
            user: as_i64(user.get()),
            stat: HIGHERLOWER,
            amount: self.score,
        }])
        .await?;
        tx.commit().await?;

        let goals = dispatch
            .fire_or_log(
                interaction.channel_id,
                &Event::Game(GameEvent::new(
                    "higherorlower",
                    user,
                    self.bet,
                    self.payout,
                    self.payout > self.bet,
                )),
            )
            .await;
        let coins = (stored.coins + goals.coins).format();

        let result = format!("Payout: {}", self.payout.format());

        let embed = CreateEmbed::new()
            .title("Higher or Lower")
            .description(format!(
                "{}\n\nYou guessed wrong! Final score: `{}`\n\n{result}\nYour coins: {coins}",
                self.seq.join(" "),
                self.score
            ))
            .colour(colour);

        interaction
            .create_response(
                dispatch.http,
                CreateInteractionResponse::UpdateMessage(
                    CreateInteractionResponseMessage::new()
                        .embed(embed)
                        .components(Vec::new()),
                ),
            )
            .await?;

        Ok(())
    }
}

impl TryFrom<&ComponentInteraction> for HigherLower {
    type Error = GamblingError;

    fn try_from(value: &ComponentInteraction) -> Result<Self> {
        let desc = value
            .message
            .as_ref()
            .embeds
            .first()
            .and_then(|embed| embed.description.as_deref())
            .ok_or_else(|| {
                GamblingError::Internal(
                    "higher-lower message missing embed description".to_string(),
                )
            })?;

        let mut lines = desc.lines();
        let seq_line = lines.next().ok_or_else(|| {
            GamblingError::Internal("higher-lower message has no lines".to_string())
        })?;
        let payout_line = lines.nth(1).ok_or_else(|| {
            GamblingError::Internal(
                "higher-lower message missing payout line".to_string(),
            )
        })?;
        let stake_line = lines.nth(1).ok_or_else(|| {
            GamblingError::Internal(
                "higher-lower message missing stake line".to_string(),
            )
        })?;

        let seq = seq_line
            .get(2..)
            .unwrap_or("")
            .split_whitespace()
            .map(String::from)
            .collect::<Vec<_>>();

        let payout = payout_line
            .strip_prefix("Current Payout: ")
            .ok_or_else(|| {
                GamblingError::Internal("payout line missing prefix".to_string())
            })?
            .replace(',', "")
            .parse()
            .map_err(|_e| {
                GamblingError::Internal("payout parse failed".to_string())
            })?;

        let parse_field = |field: &str, prefix: &str| -> Result<i64> {
            field
                .trim()
                .strip_prefix(prefix)
                .ok_or_else(|| {
                    GamblingError::Internal(format!("missing '{prefix}' prefix"))
                })?
                .replace(',', "")
                .parse()
                .map_err(|_e| {
                    GamblingError::Internal(format!("{prefix} parse failed"))
                })
        };

        let (bet_field, score_field) =
            stake_line.split_once('|').ok_or_else(|| {
                GamblingError::Internal("stake line missing separator".to_string())
            })?;

        let bet = parse_field(bet_field, "Bet: ")?;
        let score = parse_field(score_field, "Streak: ")?;

        let used_cards = seq
            .iter()
            .filter_map(|s| parse_emoji(s))
            .map(|emoji| emoji.id)
            .collect::<HashSet<_>>();

        let mut deck = CARD_DECK
            .get()
            .ok_or_else(|| {
                GamblingError::Internal("CARD_DECK not initialized".to_string())
            })?
            .iter()
            .copied()
            .filter(|id| !used_cards.contains(id))
            .collect::<Vec<_>>();
        deck.shuffle(&mut rng());

        Ok(Self { seq, deck, payout, bet, score })
    }
}
