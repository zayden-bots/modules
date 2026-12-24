pub mod control_panel;
pub mod queue_pager;

use std::sync::Arc;

pub use control_panel::ControlPanel;
pub use queue_pager::QueuePager;
use serenity::all::{ComponentInteraction, GuildId, Http};
use songbird::Songbird;
use zayden_app::config::MusicSettingsRow;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, Identity};

use crate::error::{MusicError, Result};
use crate::manager::MusicManager;
use crate::permissions;
use crate::resolve::TrackResolver;
use crate::voice::Playback;

pub struct PanelServices {
    pub http: Arc<Http>,
    pub songbird: Arc<Songbird>,
    pub music: Arc<MusicManager>,
    pub resolver: Arc<dyn TrackResolver>,
    pub app: Arc<AppState>,
    pub caps: Arc<Capabilities>,
}

pub struct PanelCtx<'a> {
    pub http: &'a Http,
    pub http_owned: Arc<Http>,
    pub interaction: &'a ComponentInteraction,
    pub guild_id: GuildId,
    pub me: Identity,
    pub songbird: Arc<Songbird>,
    pub music: Arc<MusicManager>,
    pub resolver: Arc<dyn TrackResolver>,
    pub app: Arc<AppState>,
    pub caps: Arc<Capabilities>,
}

impl<'a> PanelCtx<'a> {
    pub fn new(
        http: &'a Http,
        interaction: &'a ComponentInteraction,
        me: Identity,
        services: PanelServices,
    ) -> Result<Self> {
        let guild_id = interaction.guild_id.ok_or(MusicError::MissingGuildId)?;
        Ok(Self {
            http,
            http_owned: services.http,
            interaction,
            guild_id,
            me,
            songbird: services.songbird,
            music: services.music,
            resolver: services.resolver,
            app: services.app,
            caps: services.caps,
        })
    }

    #[must_use]
    pub fn playback(&self) -> Playback {
        Playback {
            http: Arc::clone(&self.http_owned),
            songbird: Arc::clone(&self.songbird),
            music: Arc::clone(&self.music),
            resolver: Arc::clone(&self.resolver),
        }
    }

    pub async fn settings(&self) -> Result<Arc<MusicSettingsRow>> {
        let guild_id = zayden_core::as_i64(self.guild_id.get());
        Ok(self.app.settings.music.get(guild_id).await?)
    }

    pub async fn require_control(&self, settings: &MusicSettingsRow) -> Result<()> {
        let room =
            permissions::current_room(&self.app, &self.caps, self.me, self.guild_id)
                .await;
        permissions::require_control(
            self.interaction.user.id,
            self.interaction.member.as_deref(),
            settings.dj_role_id,
            room.as_ref(),
        )
    }
}

pub const CONTROL_PANEL_PREFIX: &str = "music_control:";
pub const QUEUE_PAGER_PREFIX: &str = "music_queue_page:";
