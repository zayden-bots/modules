use serenity::all::{GenericChannelId, Http};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::EmojiCache;

use super::{Event, EventRow};
use crate::goals::GoalHandler;
use crate::{GamblingManager, Result};

pub struct Dispatch<'a> {
    http: &'a Http,
    pool: &'a PgPool,
    slot: Slot,
    emojis: &'a EmojiCache,
}

impl<'a> Dispatch<'a> {
    pub const fn new(
        http: &'a Http,
        pool: &'a PgPool,
        slot: Slot,
        emojis: &'a EmojiCache,
    ) -> Self {
        Self { http, pool, slot, emojis }
    }

    /// Fires an event whose own changes are already stored, and pays what its goals
    /// award.
    pub async fn fire_and_pay(
        &self,
        channel: GenericChannelId,
        row: &mut dyn EventRow,
        event: Event,
    ) -> Result<()> {
        let before = (row.coins(), row.gems());
        let user = self.fire(channel, row, event).await?.user_id();
        let (coins, gems) = (row.coins() - before.0, row.gems() - before.1);
        if coins == 0 && gems == 0 {
            return Ok(());
        }

        let mut tx = self.pool.begin().await?;
        if coins != 0 {
            GamblingManager::add_coins(&mut tx, self.slot, user, coins).await?;
        }
        if gems != 0 {
            GamblingManager::add_gems(&mut tx, self.slot, user, gems).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn fire(
        &self,
        channel: GenericChannelId,
        row: &mut dyn EventRow,
        event: Event,
    ) -> Result<Event> {
        GoalHandler::process_goals(
            self.http,
            self.pool,
            self.slot,
            self.emojis,
            channel,
            row,
            event,
        )
        .await
    }
}
