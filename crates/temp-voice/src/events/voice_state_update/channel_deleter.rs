use serenity::all::{ChannelId, GuildId, Http, JsonErrorCode};
use sqlx::PgPool;
use tracing::debug;
use zayden_app::presence::{Presence, VoiceMove};
use zayden_core::as_u64;

use crate::error::has_code;
use crate::presence::occupants;
use crate::{Result, TempVoiceError, TempVoiceRow, VoiceChannelRow, delete_channel};

pub async fn channel_deleter(
    http: &Http,
    pool: &PgPool,
    presence: &Presence,
    moved: &VoiceMove,
) -> Result<()> {
    let Some(left) = moved.from.filter(|from| moved.to != Some(*from)) else {
        return Ok(());
    };

    delete_if_empty(
        http,
        pool,
        presence,
        GuildId::new(as_u64(moved.guild)),
        ChannelId::new(as_u64(left)),
    )
    .await
}

/// Leaves alone what this module doesn't own: untracked channels, persistent ones
/// and those outside the configured category.
pub async fn delete_if_empty(
    http: &Http,
    pool: &PgPool,
    presence: &Presence,
    guild_id: GuildId,
    channel_id: ChannelId,
) -> Result<()> {
    if !occupants(presence, guild_id, channel_id).is_empty() {
        return Ok(());
    }

    let Some(row) = VoiceChannelRow::get(pool, channel_id).await? else {
        debug!(%channel_id, "channel not tracked as a temp-voice channel");
        return Ok(());
    };

    if row.is_persistent() {
        debug!(%channel_id, "persistent channel; user opted out of auto-deletion");
        return Ok(());
    }

    let guild_data = match TempVoiceRow::get(pool, guild_id).await {
        Ok(row) => row,
        Err(sqlx::Error::RowNotFound) => {
            debug!(%guild_id, "no temp-voice configuration found for guild");
            return Ok(());
        },
        Err(e) => return Err(e.into()),
    };

    if guild_data.creator_channel() == Some(channel_id) {
        debug!(%channel_id, "channel is the creator channel; skipping cleanup");
        return Ok(());
    }

    let channel = match channel_id.to_guild_channel(http, Some(guild_id)).await {
        Err(e) if has_code(&e, &JsonErrorCode::UnknownChannel) => {
            row.delete(pool).await?;
            return Ok(());
        },
        r => r?,
    };

    let Some(category) = guild_data.category() else {
        return Err(TempVoiceError::Internal(format!(
            "guild {guild_id} has no temp-voice category configured"
        )));
    };

    let Some(parent) = channel.parent_id else {
        return Err(TempVoiceError::Internal(format!(
            "channel {channel_id} has no parent category"
        )));
    };
    if parent != category {
        return Err(TempVoiceError::Internal(format!(
            "channel {channel_id} is not in the configured temp-voice category {category} (actual parent: {parent})"
        )));
    }

    if !occupants(presence, guild_id, channel_id).is_empty() {
        debug!(%channel_id, "someone joined before the channel was deleted");
        return Ok(());
    }

    // The row goes last: a channel Discord refuses to delete stays tracked.
    delete_channel(http, channel_id, "Empty temporary voice channel").await?;
    row.delete(pool).await?;

    Ok(())
}
