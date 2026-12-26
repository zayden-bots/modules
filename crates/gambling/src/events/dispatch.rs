use serenity::all::{
    CreateMessage,
    GenericChannelId,
    GuildId,
    Http,
    HttpError,
    JsonErrorCode,
};
use sqlx::{PgPool, Postgres, Transaction};
use tracing::error;
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, EmojiCache};

use super::Event;
use crate::goals::{Advance, Draw, GoalsManager, notice};
use crate::{GamblingError, GameDelta, GameRow, Result};

#[derive(Clone, Copy)]
pub struct Dispatch<'a> {
    pub(crate) http: &'a Http,
    pub(crate) pool: &'a PgPool,
    pub(crate) slot: Slot,
    pub(crate) emojis: &'a EmojiCache,
    caps: &'a Capabilities,
    guild: Option<GuildId>,
}

impl<'a> Dispatch<'a> {
    pub const fn new(
        http: &'a Http,
        pool: &'a PgPool,
        slot: Slot,
        emojis: &'a EmojiCache,
        caps: &'a Capabilities,
        guild: Option<GuildId>,
    ) -> Self {
        Self { http, pool, slot, emojis, caps, guild }
    }

    /// Moves the goals an event counts for, pays them, then posts about them. The
    /// event's own changes must already be committed.
    pub async fn fire(
        &self,
        channel: GenericChannelId,
        event: &Event,
    ) -> Result<Advance> {
        let user = event.user_id();

        let mut tx = self.pool.begin().await?;
        let draw =
            Draw::load(&mut tx, self.caps, self.slot, self.guild, user).await?;
        let advance =
            GoalsManager::advance(&mut tx, self.slot, user, event, &draw).await?;
        tx.commit().await?;

        self.announce(channel, &advance).await;
        Ok(advance)
    }

    /// `fire` for a reply that must still be sent: what it reports already happened,
    /// so failed goals are logged and count as no reward.
    pub async fn fire_or_log(
        &self,
        channel: GenericChannelId,
        event: &Event,
    ) -> Advance {
        self.fire(channel, event).await.unwrap_or_else(|error| {
            error!(?error, user_id = %event.user_id(), "daily goals failed");
            Advance::default()
        })
    }

    /// Stores a finished game, then fires its event. Returns the coins the player
    /// has after both.
    pub async fn settle(
        &self,
        channel: GenericChannelId,
        delta: &GameDelta,
        event: &Event,
    ) -> Result<i64> {
        self.settle_tx(self.pool.begin().await?, channel, delta, event).await
    }

    /// `settle` that ends a transaction the game already began.
    pub async fn settle_tx(
        &self,
        mut tx: Transaction<'_, Postgres>,
        channel: GenericChannelId,
        delta: &GameDelta,
        event: &Event,
    ) -> Result<i64> {
        let stored = GameRow::commit_tx(&mut tx, self.slot, event.user_id(), delta)
            .await?
            .ok_or(GamblingError::TransactionConflict)?;
        tx.commit().await?;
        Ok(stored.coins + self.fire_or_log(channel, event).await.coins)
    }

    /// The reward is already paid, so a failure is only logged.
    async fn announce(&self, channel: GenericChannelId, advance: &Advance) {
        let embeds = match notice::embeds(advance, self.emojis.emoji("heads").ok()) {
            Ok(embeds) => embeds,
            Err(error) => {
                error!(?error, "can't write the message for a completed goal");
                return;
            },
        };
        for embed in embeds {
            let message = CreateMessage::new().embed(embed);
            match channel.send_message(self.http, message).await {
                Ok(_) => {},
                // Missing "Send Message" permission
                Err(serenity::Error::Http(HttpError::UnsuccessfulRequest(resp)))
                    if resp.error.code == JsonErrorCode::MissingAccess => {},
                Err(error) => {
                    error!(?error, channel_id = %channel, "can't post a completed goal");
                },
            }
        }
    }
}
