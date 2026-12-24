mod command;
mod components;

use std::sync::Arc;

use async_trait::async_trait;
use command::Music;
use components::{ControlPanel, QueuePager};
use serenity::all::{GuildId, VoiceState};
use songbird::Songbird;
use zayden_app::presence::VoiceMove;
use zayden_core::error::HandlerError;
use zayden_core::{
    EventCtx,
    EventKind,
    Module,
    ModuleCtx,
    ModuleError,
    OverlapError,
    RegistryBuilder,
    as_i64,
    as_u64,
};

use crate::resolver_config::build_resolver;
use crate::{MusicManager, TrackResolver, voice};

pub struct MusicModule {
    songbird: Arc<Songbird>,
    music: Arc<MusicManager>,
    resolver: Arc<dyn TrackResolver>,
}

impl MusicModule {
    pub async fn from_config(
        cx: &ModuleCtx<'_>,
        songbird: Arc<Songbird>,
    ) -> Result<Self, ModuleError> {
        let music = Arc::new(MusicManager::new());
        let resolver = build_resolver(cx.config).await?;
        Ok(Self { songbird, music, resolver })
    }
}

#[async_trait]
impl Module for MusicModule {
    fn id(&self) -> &'static str {
        "music"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_command(Music {
            songbird: Arc::clone(&self.songbird),
            manager: Arc::clone(&self.music),
            resolver: Arc::clone(&self.resolver),
        })
        .add_component(ControlPanel {
            songbird: Arc::clone(&self.songbird),
            music: Arc::clone(&self.music),
            resolver: Arc::clone(&self.resolver),
        })?
        .add_component(QueuePager {
            songbird: Arc::clone(&self.songbird),
            music: Arc::clone(&self.music),
            resolver: Arc::clone(&self.resolver),
        })?;

        Ok(())
    }

    fn events(&self) -> &'static [EventKind] {
        &[EventKind::VoiceStateUpdate]
    }

    /// Only a bot that was disconnected ends its session; a move keeps playing.
    async fn on_voice(
        &self,
        cx: &EventCtx<'_>,
        moved: &VoiceMove,
        _state: &VoiceState,
    ) -> Result<(), HandlerError> {
        if moved.to.is_some() || moved.user != as_i64(cx.me.user_id.get()) {
            return Ok(());
        }

        let guild_id = GuildId::new(as_u64(moved.guild));
        voice::end_lost_session(&self.songbird, &self.music, guild_id).await?;
        Ok(())
    }
}
