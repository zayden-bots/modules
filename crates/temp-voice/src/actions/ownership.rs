use serenity::all::{ChannelId, GuildId, Http, UserId};
use sqlx::PgPool;
use zayden_app::presence::Presence;

use super::{is_in_room, require_owner};
use crate::error::PermissionError;
use crate::staff::PersistAccess;
use crate::{
    Result,
    TempVoiceError,
    VoiceChannelRow,
    owner_perms,
    revoke_previous_owner,
};

pub async fn claim(
    http: &Http,
    pool: &PgPool,
    presence: &Presence,
    guild_id: GuildId,
    channel_id: ChannelId,
    row: VoiceChannelRow,
    user_id: UserId,
) -> Result<String> {
    if row.is_owner(user_id) {
        return Err(TempVoiceError::UserIsOwner);
    }

    if row.is_persistent() {
        return Err(TempVoiceError::PersistentOwner);
    }

    if !is_in_room(presence, guild_id, &row, user_id) {
        return Err(TempVoiceError::ClaimerNotInChannel);
    }

    if is_in_room(presence, guild_id, &row, row.owner_id()) {
        return Err(TempVoiceError::OwnerInChannel);
    }

    let previous_owner = row.owner_id();

    if !VoiceChannelRow::claim(pool, channel_id, previous_owner, user_id).await? {
        return Err(TempVoiceError::ClaimFailed);
    }

    channel_id
        .create_permission(http, owner_perms(user_id), Some("Channel claimed"))
        .await?;

    if let Some(kind) = revoke_previous_owner(previous_owner, user_id) {
        channel_id.delete_permission(http, kind, Some("Channel claimed")).await?;
    }

    Ok("Claimed channel.".to_string())
}

pub async fn transfer(
    http: &Http,
    pool: &PgPool,
    channel_id: ChannelId,
    mut row: VoiceChannelRow,
    user_id: UserId,
    target: UserId,
) -> Result<String> {
    require_owner(&row, user_id)?;

    if row.is_persistent() {
        return Err(TempVoiceError::PersistentOwner);
    }

    let previous_owner = row.owner_id();

    row.set_owner(target);
    row.save(pool).await?;

    channel_id
        .create_permission(http, owner_perms(target), Some("Channel transfered"))
        .await?;

    if let Some(kind) = revoke_previous_owner(previous_owner, target) {
        channel_id.delete_permission(http, kind, Some("Channel transfered")).await?;
    }

    Ok("Transferred channel.".to_string())
}

async fn has_persistent_channel(
    http: &Http,
    pool: &PgPool,
    guild_id: GuildId,
    owner_id: UserId,
) -> Result<bool> {
    let owned = VoiceChannelRow::persistent_channels(pool, owner_id).await?;
    if owned.is_empty() {
        return Ok(false);
    }

    let channels = guild_id.channels(http).await?;

    Ok(owned.iter().any(|id| channels.contains_key(id)))
}

pub async fn persist(
    http: &Http,
    pool: &PgPool,
    guild_id: GuildId,
    mut row: VoiceChannelRow,
    user_id: UserId,
    access: PersistAccess,
) -> Result<String> {
    match access {
        PersistAccess::Any => {},
        PersistAccess::Own => {
            require_owner(&row, user_id)?;

            if !row.is_persistent()
                && has_persistent_channel(http, pool, guild_id, user_id).await?
            {
                return Err(TempVoiceError::MaxChannels);
            }
        },
        PersistAccess::None => {
            return Err(TempVoiceError::MissingPermissions(
                PermissionError::NotStaff,
            ));
        },
    }

    row.toggle_persist();
    let state = if row.is_persistent() { "enabled" } else { "disabled" };

    row.save(pool).await?;

    Ok(format!("Channel persistence is now {state}."))
}

pub async fn delete(
    http: &Http,
    pool: &PgPool,
    channel_id: ChannelId,
    row: VoiceChannelRow,
    user_id: UserId,
) -> Result<String> {
    require_owner(&row, user_id)?;

    row.delete(pool).await?;

    channel_id.widen().delete(http, Some("User deleted channel")).await?;

    Ok("Channel deleted.".to_string())
}
