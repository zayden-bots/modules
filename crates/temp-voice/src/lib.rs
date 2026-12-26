pub mod actions;
pub mod commands;
pub mod components;
mod discord;
pub mod error;
pub mod events;
pub mod guild_manager;
pub mod presence;
pub mod rooms;
pub mod staff;
pub mod voice_channel_manager;

use std::time::Duration;

pub use commands::VoiceCommand;
pub use discord::TempVoiceModule;
use error::has_code;
pub use error::{Result, TempVoiceError};
pub use guild_manager::TempVoiceRow;
pub use rooms::OwnedRooms;
use serenity::all::{
    ChannelId,
    GuildId,
    Http,
    JsonErrorCode,
    PermissionOverwrite,
    PermissionOverwriteType,
    Permissions,
    UserId,
};
pub use voice_channel_manager::VoiceChannelRow;
use zayden_app::presence::Presence;

use crate::presence::occupants;

pub(crate) const MODULE: &str = "temp_voice";

/// Deletes a channel; one that is already gone counts as deleted.
pub(crate) async fn delete_channel(
    http: &Http,
    channel_id: ChannelId,
    reason: &str,
) -> serenity::Result<()> {
    match channel_id.widen().delete(http, Some(reason)).await {
        Err(e) if !has_code(&e, &JsonErrorCode::UnknownChannel) => Err(e),
        _ => Ok(()),
    }
}

/// Whether the channel is gone.
pub(crate) async fn discard_channel(
    http: &Http,
    channel_id: ChannelId,
    reason: &str,
) -> bool {
    let deleted = delete_channel(http, channel_id, reason).await;
    if let Err(e) = &deleted {
        tracing::error!(
            error = ?e,
            %channel_id,
            "failed to delete an unused temp voice channel",
        );
    }
    deleted.is_ok()
}

pub(crate) async fn delete_voice_channel_if_inactive(
    http: &Http,
    presence: &Presence,
    guild_id: GuildId,
    channel_id: ChannelId,
) -> bool {
    tokio::time::sleep(Duration::from_mins(1)).await;

    occupants(presence, guild_id, channel_id).is_empty()
        && discard_channel(http, channel_id, "Empty and inactive channel").await
}

#[must_use]
pub fn owner_perms(user: UserId) -> PermissionOverwrite {
    PermissionOverwrite {
        allow: Permissions::VIEW_CHANNEL
            | Permissions::MANAGE_CHANNELS
            | Permissions::CONNECT
            | Permissions::SPEAK
            | Permissions::USE_SOUNDBOARD
            | Permissions::USE_EXTERNAL_SOUNDS
            | Permissions::USE_VAD
            | Permissions::PRIORITY_SPEAKER
            | Permissions::MUTE_MEMBERS
            | Permissions::DEAFEN_MEMBERS
            | Permissions::MOVE_MEMBERS
            | Permissions::SET_VOICE_CHANNEL_STATUS
            | Permissions::SEND_MESSAGES
            | Permissions::EMBED_LINKS
            | Permissions::ATTACH_FILES
            | Permissions::ADD_REACTIONS
            | Permissions::USE_EXTERNAL_EMOJIS
            | Permissions::USE_EXTERNAL_STICKERS
            | Permissions::MANAGE_MESSAGES
            | Permissions::READ_MESSAGE_HISTORY
            | Permissions::SEND_TTS_MESSAGES
            | Permissions::SEND_VOICE_MESSAGES
            | Permissions::SEND_POLLS
            | Permissions::USE_APPLICATION_COMMANDS
            | Permissions::USE_EMBEDDED_ACTIVITIES
            | Permissions::USE_EXTERNAL_APPS,
        deny: Permissions::empty(),
        kind: PermissionOverwriteType::Member(user),
    }
}

#[must_use]
pub fn revoke_previous_owner(
    previous: UserId,
    new: UserId,
) -> Option<PermissionOverwriteType> {
    (previous != new).then_some(PermissionOverwriteType::Member(previous))
}
