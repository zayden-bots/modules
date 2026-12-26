mod access;
mod ownership;
mod privacy;
mod settings;

pub use access::{block, invite, kick, password, trust};
pub use ownership::{claim, delete, persist, transfer};
pub use privacy::privacy;
use serenity::all::{GuildId, UserId};
pub use settings::{bitrate, limit, region, rename};
use zayden_app::presence::Presence;

use crate::error::PermissionError;
use crate::presence::channel_of;
use crate::{Result, TempVoiceError, VoiceChannelRow};

fn require_trusted(row: &VoiceChannelRow, user_id: UserId) -> Result<()> {
    if row.is_trusted(user_id) {
        Ok(())
    } else {
        Err(TempVoiceError::MissingPermissions(PermissionError::NotTrusted))
    }
}

fn require_owner(row: &VoiceChannelRow, user_id: UserId) -> Result<()> {
    if row.is_owner(user_id) {
        Ok(())
    } else {
        Err(TempVoiceError::MissingPermissions(PermissionError::NotOwner))
    }
}

fn is_in_room(
    presence: &Presence,
    guild_id: GuildId,
    row: &VoiceChannelRow,
    user_id: UserId,
) -> bool {
    channel_of(presence, guild_id, user_id) == Some(row.channel_id())
}
