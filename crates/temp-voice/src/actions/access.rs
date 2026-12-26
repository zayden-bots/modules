use contracts::privacy::{DIRECT_MESSAGES, is_allowed};
use serenity::all::{
    ChannelId,
    CreateMessage,
    EditChannel,
    GuildId,
    Http,
    Mentionable,
    PermissionOverwrite,
    PermissionOverwriteType,
    Permissions,
    UserId,
};
use sqlx::PgPool;
use zayden_app::presence::Presence;

use super::{is_in_room, require_owner, require_trusted};
use crate::{Result, TempVoiceError, VoiceChannelRow, owner_perms};

pub async fn trust(
    http: &Http,
    pool: &PgPool,
    channel_id: ChannelId,
    mut row: VoiceChannelRow,
    user_id: UserId,
    target: UserId,
) -> Result<String> {
    require_owner(&row, user_id)?;

    row.trust(target);
    row.save(pool).await?;

    channel_id
        .create_permission(
            http,
            PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL
                    | Permissions::MANAGE_CHANNELS
                    | Permissions::CONNECT
                    | Permissions::SET_VOICE_CHANNEL_STATUS,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(target),
            },
            Some("User trusted"),
        )
        .await?;

    Ok("Set user to trusted.".to_string())
}

pub async fn invite(
    http: &Http,
    pool: &PgPool,
    channel_id: ChannelId,
    row: &VoiceChannelRow,
    user_id: UserId,
    target: UserId,
) -> Result<String> {
    require_trusted(row, user_id)?;

    let takes_messages = is_allowed(pool, &DIRECT_MESSAGES, target).await?;

    channel_id
        .create_permission(
            http,
            PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL | Permissions::CONNECT,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(target),
            },
            Some("User invited to channel"),
        )
        .await?;

    if !takes_messages {
        return Ok("They can join now, but they don't take invites by direct message. Let them know yourself.".to_string());
    }

    let message = CreateMessage::new()
        .content(format!("You have been invited to {}.", channel_id.mention()));

    Ok(match target.direct_message(http, message).await {
        Ok(_) => "Sent invite to user.",
        Err(_) => "Invited user, but failed to send DM.",
    }
    .to_string())
}

pub async fn kick(
    http: &Http,
    presence: &Presence,
    guild_id: GuildId,
    row: &VoiceChannelRow,
    user_id: UserId,
    target: UserId,
) -> Result<String> {
    require_trusted(row, user_id)?;

    if !is_in_room(presence, guild_id, row, target) {
        return Err(TempVoiceError::TargetNotInChannel);
    }

    guild_id.disconnect_member(http, target).await?;

    Ok("User kicked from channel.".to_string())
}

pub async fn block(
    http: &Http,
    pool: &PgPool,
    presence: &Presence,
    guild_id: GuildId,
    mut row: VoiceChannelRow,
    user_id: UserId,
    target: UserId,
) -> Result<String> {
    require_trusted(&row, user_id)?;

    row.block(target);
    row.clone().save(pool).await?;

    row.channel_id()
        .create_permission(
            http,
            PermissionOverwrite {
                allow: Permissions::empty(),
                deny: Permissions::all(),
                kind: PermissionOverwriteType::Member(target),
            },
            Some("User blocked from channel"),
        )
        .await?;

    if is_in_room(presence, guild_id, &row, target) {
        guild_id.disconnect_member(http, target).await?;
    }

    Ok("Set user to blocked.".to_string())
}

pub async fn password(
    http: &Http,
    pool: &PgPool,
    guild_id: GuildId,
    channel_id: ChannelId,
    mut row: VoiceChannelRow,
    user_id: UserId,
    pass: String,
) -> Result<String> {
    require_owner(&row, user_id)?;

    row.password = Some(pass);
    row.save(pool).await?;

    let perms = vec![owner_perms(user_id), PermissionOverwrite {
        allow: Permissions::empty(),
        deny: Permissions::CONNECT,
        kind: PermissionOverwriteType::Role(guild_id.everyone_role()),
    }];

    channel_id.edit(http, EditChannel::new().permissions(perms)).await?;

    Ok("Password set.".to_string())
}
