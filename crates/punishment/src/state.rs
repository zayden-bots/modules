use std::collections::HashMap;
use std::sync::Arc;

use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::config::GuildSettings;
use zayden_app::mod_log::Editor;

use crate::error::Result;
use crate::settings::{self, PunishmentSettings};
use crate::store;
use crate::typing::TypingTracker;

const CAPACITY: u64 = 10_000;

/// Thread id to the member writing in it.
pub(crate) type ActiveThreads = HashMap<i64, i64>;

pub(crate) struct PunishmentState {
    settings: GuildSettings<(i64, Slot), PunishmentSettings>,
    active: GuildSettings<(i64, Slot), Arc<ActiveThreads>>,
    pub(crate) typing: TypingTracker,
}

impl PunishmentState {
    pub(crate) fn new() -> Self {
        Self {
            settings: GuildSettings::new(CAPACITY),
            active: GuildSettings::new(CAPACITY),
            typing: TypingTracker::new(),
        }
    }

    pub(crate) async fn settings(
        &self,
        pool: &PgPool,
        guild_id: i64,
        slot: Slot,
    ) -> Result<PunishmentSettings> {
        let key = (guild_id, slot);
        if let Some(settings) = self.settings.get(&key).await {
            return Ok(settings);
        }
        let settings = settings::get(pool, guild_id, slot).await?;
        self.settings.insert(key, settings).await;
        Ok(settings)
    }

    pub(crate) async fn set_settings(
        &self,
        pool: &PgPool,
        guild_id: i64,
        slot: Slot,
        channel_id: Option<i64>,
        role_id: Option<i64>,
        by: Editor,
    ) -> Result<PunishmentSettings> {
        let settings =
            settings::set(pool, guild_id, slot, channel_id, role_id, by).await?;
        self.settings.insert((guild_id, slot), settings).await;
        Ok(settings)
    }

    pub(crate) async fn active(
        &self,
        pool: &PgPool,
        guild_id: i64,
        slot: Slot,
    ) -> Result<Arc<ActiveThreads>> {
        match self.active.get(&(guild_id, slot)).await {
            Some(active) => Ok(active),
            None => self.refresh(pool, guild_id, slot).await,
        }
    }

    pub(crate) async fn refresh(
        &self,
        pool: &PgPool,
        guild_id: i64,
        slot: Slot,
    ) -> Result<Arc<ActiveThreads>> {
        let active = Arc::new(store::active_threads(pool, guild_id, slot).await?);
        self.active.insert((guild_id, slot), Arc::clone(&active)).await;
        Ok(active)
    }

    pub(crate) async fn forget(&self, guild_id: i64, slot: Slot) {
        self.active.invalidate(&(guild_id, slot)).await;
    }
}
