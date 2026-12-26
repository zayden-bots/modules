use std::time::Duration;

use serenity::all::{
    ComponentInteraction,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    Http,
    MessageId,
    UserId,
};
use sqlx::{PgPool, Postgres, Transaction};
use tokio::time::timeout;
use zayden_app::applications::Slot;
use zayden_app::receipts;
use zayden_core::{as_i64, message_metadata};

use crate::{GamblingError, GamblingManager, Result};

const CONSUMER: &str = "gambling.turns";
/// Discord drops an interaction that isn't answered by then.
const ANSWER_WITHIN: Duration = Duration::from_secs(3);

/// One position of a game that lives only in its message. `number` must grow with
/// every move, so two presses on the same board name the same turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    pub owner: UserId,
    pub message: MessageId,
    pub number: usize,
}

impl Turn {
    pub fn of(interaction: &ComponentInteraction, number: usize) -> Result<Self> {
        Ok(Self {
            owner: message_metadata(&interaction.message)?.user.id,
            message: interaction.message.id,
            number,
        })
    }

    /// Opens the transaction that plays this turn; `None` when another press already
    /// played it. A rollback gives the turn back.
    pub async fn play(
        self,
        pool: &PgPool,
        slot: Slot,
    ) -> sqlx::Result<Option<Transaction<'static, Postgres>>> {
        let mut tx = pool.begin().await?;
        let key = format!("{}:{}", self.message, self.number);
        let owner = as_i64(self.owner.get());
        let new = receipts::claim(&mut tx, CONSUMER, slot, owner, &key).await?;
        Ok(new.then_some(tx))
    }
}

/// Shows the next position, then commits the move, so it can be made again when
/// Discord didn't take the update. For moves that pay nothing out.
pub(crate) async fn show_move(
    http: &Http,
    interaction: &ComponentInteraction,
    tx: Transaction<'_, Postgres>,
    position: CreateInteractionResponseMessage<'_>,
) -> Result<()> {
    let update = CreateInteractionResponse::UpdateMessage(position);
    in_time(interaction.create_response(http, update)).await?;
    tx.commit().await?;
    Ok(())
}

/// Gives the opening stake back when Discord didn't show the board to play on.
pub(crate) async fn refund_unless_shown<T>(
    pool: &PgPool,
    slot: Slot,
    player: UserId,
    stake: i64,
    shown: serenity::Result<T>,
) -> Result<()> {
    if let Err(error) = shown {
        let mut conn = pool.acquire().await?;
        GamblingManager::add_coins(&mut conn, slot, player, stake).await?;
        return Err(error.into());
    }
    Ok(())
}

/// Limits a Discord call that a transaction waits for.
pub(crate) async fn in_time<T>(
    call: impl Future<Output = serenity::Result<T>>,
) -> Result<T> {
    let answer = timeout(ANSWER_WITHIN, call)
        .await
        .map_err(|_elapsed| GamblingError::internal("Discord took too long"))?;
    Ok(answer?)
}

/// Answers a press that came too late, so Discord doesn't call it failed.
pub(crate) async fn ignore_press(
    http: &Http,
    interaction: &ComponentInteraction,
) -> Result<()> {
    interaction
        .create_response(http, CreateInteractionResponse::Acknowledge)
        .await?;
    Ok(())
}
