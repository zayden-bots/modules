use std::sync::Arc;

use dashmap::DashMap;
use serenity::all::{GenericChannelId, GuildId};
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::player::GuildPlayer;

#[derive(Default)]
pub struct MusicManager {
    players: DashMap<GuildId, Arc<Mutex<GuildPlayer>>>,
    sessions: DashMap<GuildId, Arc<Mutex<()>>>,
}

impl MusicManager {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Held while a session starts or ends, so neither sees the other half done.
    pub async fn lock_session(&self, guild_id: GuildId) -> OwnedMutexGuard<()> {
        let lock = Arc::clone(self.sessions.entry(guild_id).or_default().value());
        lock.lock_owned().await
    }

    /// Whether the player still belongs to the server's session.
    #[must_use]
    pub fn is_current(
        &self,
        guild_id: GuildId,
        player: &Arc<Mutex<GuildPlayer>>,
    ) -> bool {
        self.players.get(&guild_id).is_some_and(|entry| Arc::ptr_eq(&entry, player))
    }

    #[must_use]
    pub fn get_or_create_player(
        &self,
        guild_id: GuildId,
        text_channel: GenericChannelId,
        default_volume: u8,
    ) -> Arc<Mutex<GuildPlayer>> {
        Arc::clone(
            self.players
                .entry(guild_id)
                .or_insert_with(|| {
                    Arc::new(Mutex::new(GuildPlayer::new(
                        text_channel,
                        default_volume,
                    )))
                })
                .value(),
        )
    }

    #[must_use]
    pub fn get(&self, guild_id: GuildId) -> Option<Arc<Mutex<GuildPlayer>>> {
        self.players.get(&guild_id).map(|entry| Arc::clone(&entry))
    }

    #[must_use]
    pub fn remove(&self, guild_id: GuildId) -> Option<Arc<Mutex<GuildPlayer>>> {
        self.players.remove(&guild_id).map(|(_, player)| player)
    }
}
