use std::collections::HashSet;
use std::sync::Arc;

use contracts::Room;
use serenity::all::{ChannelId, CommandInteraction, GuildId, Http, UserId};
use songbird::{Call, Songbird};
use tokio::sync::Mutex;
use zayden_app::config::MusicSettingsRow;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, Identity};

use crate::error::{MusicError, Result};
use crate::manager::MusicManager;
use crate::player::AnnounceConfig;
use crate::resolve::TrackResolver;
use crate::voice::{Playback, SessionRequest};
use crate::{permissions, voice};

pub struct MusicServices {
    pub http: Arc<Http>,
    pub songbird: Arc<Songbird>,
    pub music: Arc<MusicManager>,
    pub resolver: Arc<dyn TrackResolver>,
    pub app: Arc<AppState>,
    pub caps: Arc<Capabilities>,
}

pub struct MusicCtx<'a> {
    pub http: &'a Http,
    pub http_owned: Arc<Http>,
    pub interaction: &'a CommandInteraction,
    pub guild_id: GuildId,
    pub me: Identity,
    pub songbird: Arc<Songbird>,
    pub music: Arc<MusicManager>,
    pub resolver: Arc<dyn TrackResolver>,
    pub app: Arc<AppState>,
    pub caps: Arc<Capabilities>,
}

impl<'a> MusicCtx<'a> {
    pub fn new(
        http: &'a Http,
        interaction: &'a CommandInteraction,
        me: Identity,
        services: MusicServices,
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

    pub async fn settings(&self) -> Result<Arc<MusicSettingsRow>> {
        let guild_id = zayden_core::as_i64(self.guild_id.get());
        Ok(self.app.settings.music.get(guild_id).await?)
    }

    fn session_request(&self, settings: &MusicSettingsRow) -> SessionRequest {
        SessionRequest {
            guild_id: self.guild_id,
            user_id: self.interaction.user().id,
            bot_id: self.me.user_id,
            text_channel: self.interaction.channel_id,
            default_volume: u8::try_from(settings.default_volume).unwrap_or(100),
            auto_disconnect_secs: zayden_core::as_u64(i64::from(
                settings.auto_disconnect_secs,
            )),
            stay_connected: settings.stay_connected,
            announce: AnnounceConfig::from(settings),
            entitlements: Arc::clone(&self.app.entitlements),
            presence: Arc::clone(&self.app.presence),
            http: Arc::clone(&self.http_owned),
        }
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

    /// The rule for server settings, which owning a channel doesn't change.
    pub fn require_privileged(&self, settings: &MusicSettingsRow) -> Result<()> {
        self.check(settings, None)
    }

    /// The rule for the queue and playback of the channel the bot is in.
    pub async fn require_control(&self, settings: &MusicSettingsRow) -> Result<()> {
        let room =
            permissions::current_room(&self.app, &self.caps, self.me, self.guild_id)
                .await;
        self.check(settings, room.as_ref())
    }

    /// Joins the user's channel. Someone elsewhere can't take the bot away from
    /// people listening in a room they don't run.
    pub async fn ensure_session(
        &self,
        settings: &MusicSettingsRow,
    ) -> Result<(ChannelId, Arc<Mutex<Call>>)> {
        let left = permissions::room_left_by(
            &self.app,
            &self.caps,
            self.me,
            self.guild_id,
            self.interaction.user().id,
        )
        .await;
        if left.is_some() && self.check(settings, left.as_ref()).is_err() {
            return Err(MusicError::InSomeonesRoom);
        }

        voice::ensure_session(
            &self.songbird,
            &self.music,
            self.session_request(settings),
        )
        .await
    }

    fn check(&self, settings: &MusicSettingsRow, room: Option<&Room>) -> Result<()> {
        permissions::require_control(
            self.interaction.user().id,
            self.interaction.member(),
            settings.dj_role_id,
            room,
        )
    }

    pub fn bot_channel(&self) -> Result<ChannelId> {
        self.channel_of(self.me.user_id).ok_or(MusicError::NotConnected)
    }

    #[must_use]
    pub fn channel_of(&self, user_id: UserId) -> Option<ChannelId> {
        voice::channel_of(&self.app.presence, self.guild_id, user_id)
    }

    #[must_use]
    pub fn listeners(&self, channel_id: ChannelId) -> HashSet<UserId> {
        voice::humans(&self.app.presence, self.guild_id, channel_id)
    }
}
