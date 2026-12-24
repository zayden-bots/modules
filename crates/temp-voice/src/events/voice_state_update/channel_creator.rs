use std::time::Duration;

use serenity::all::{
    ChannelId,
    ChannelType,
    CreateChannel,
    CreateComponent,
    CreateMessage,
    GuildId,
    Http,
    JsonErrorCode,
    UserId,
    VoiceState,
};
use sqlx::PgPool;
use tracing::debug;
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_user;
use zayden_app::presence::{Presence, VoiceMove};
use zayden_app::state::AppState;
use zayden_core::{Capabilities, Scope, as_i64};

use super::channel_deleter::delete_if_empty;
use crate::components::build_panel;
use crate::error::has_code;
use crate::presence::{channel_of, occupants};
use crate::{
    MODULE,
    Result,
    TempVoiceError,
    TempVoiceRow,
    VoiceChannelRow,
    delete_voice_channel_if_inactive,
    discard_channel,
    owner_perms,
};

/// How long the gateway gets to report a move that Discord already accepted.
const ARRIVAL_WAIT: Duration = Duration::from_secs(5);

/// Whether the member still sits in the creator channel, which a later voice change
/// may have ended while an earlier one was being handled.
#[must_use]
pub fn is_waiting(
    presence: &Presence,
    guild_id: GuildId,
    user_id: UserId,
    creator_channel: ChannelId,
) -> bool {
    channel_of(presence, guild_id, user_id) == Some(creator_channel)
}

/// Whether a new channel has nobody in it, so no later voice change would delete it.
#[must_use]
pub fn is_abandoned(
    presence: &Presence,
    guild_id: GuildId,
    channel_id: ChannelId,
) -> bool {
    occupants(presence, guild_id, channel_id).is_empty()
}

/// Only creates while the module is on in the server.
pub async fn channel_creator(
    http: &Http,
    app: &AppState,
    caps: &Capabilities,
    slot: Slot,
    moved: &VoiceMove,
    joined: &VoiceState,
) -> Result<()> {
    if moved.to.is_none() || moved.to == moved.from {
        return Ok(());
    }

    let pool = &app.db;
    let presence = &*app.presence;
    let user_id = joined.user_id;
    let Some(guild_id) = joined.guild_id else {
        return Err(TempVoiceError::Internal(format!(
            "voice state for user {user_id} has no guild_id"
        )));
    };

    let gate = caps.gate(Scope::new(Some(guild_id), slot)).await;
    if !gate.is_some_and(|gate| gate.allows(MODULE)) {
        return Ok(());
    }

    let creator_channel =
        match TempVoiceRow::get_creator_channel(pool, guild_id).await {
            Ok(Some(channel)) => channel,
            Ok(None) | Err(sqlx::Error::RowNotFound) => {
                debug!(%guild_id, "no creator channel configured for guild");
                return Ok(());
            },
            Err(e) => return Err(e.into()),
        };

    if joined.channel_id != Some(creator_channel) {
        return Ok(());
    }

    let creator_category = match creator_channel
        .to_guild_channel(http, Some(guild_id))
        .await
        .map(|c| c.parent_id)
    {
        Ok(Some(parent_id)) => parent_id,
        Ok(None) => {
            return Err(TempVoiceError::Internal(format!(
                "creator channel {creator_channel} has no parent category"
            )));
        },
        Err(e) if has_code(&e, &JsonErrorCode::MissingAccess) => {
            debug!(
                %creator_channel,
                "missing access to creator channel's category; skipping channel creation"
            );
            return Ok(());
        },
        Err(e) => return Err(e.into()),
    };

    let Some(member) = joined.member.as_ref() else {
        return Err(TempVoiceError::Internal(format!(
            "voice state for user {user_id} in guild {guild_id} has no member field"
        )));
    };

    if !is_waiting(presence, guild_id, user_id, creator_channel) {
        debug!(%user_id, "member left the creator channel; nothing to create");
        return Ok(());
    }

    let vc_builder =
        CreateChannel::new(format!("{}'s Channel", member.display_name()))
            .kind(ChannelType::Voice)
            .category(creator_category)
            .permissions(vec![owner_perms(user_id)]);

    let vc = guild_id.create_channel(http, vc_builder).await?;

    if !is_waiting(presence, guild_id, user_id, creator_channel) {
        debug!(%user_id, channel_id = %vc.id, "member left the creator channel; dropping the new one");
        discard_channel(http, vc.id, "Member left before the move").await;
        return Ok(());
    }

    match guild_id.move_member(http, user_id, vc.id).await {
        Ok(_) => {},
        Err(e) if has_code(&e, &JsonErrorCode::TargetUserNotConnectedToVoice) => {
            let message = CreateMessage::new()
                .content("Voice channel created. You have 1 minute to join.");
            if let Err(e) = user_id.direct_message(http, message).await {
                debug!(error = ?e, %user_id, "could not tell the member about their channel");
            }

            if delete_voice_channel_if_inactive(http, presence, guild_id, vc.id)
                .await
            {
                debug!(
                    channel_id = %vc.id,
                    %user_id,
                    "deleted temp voice channel; user did not join within the timeout"
                );
                return Ok(());
            }
        },
        Err(e) => {
            discard_channel(http, vc.id, "Member could not be moved").await;
            return Err(e.into());
        },
    }

    if let Err(e) = track(pool, vc.id, user_id, &member.user.name).await {
        discard_channel(http, vc.id, "Channel could not be saved").await;
        return Err(e);
    }

    let posted = post_panel(http, vc.id).await;

    if is_abandoned(presence, guild_id, vc.id) {
        tokio::time::sleep(ARRIVAL_WAIT).await;
        delete_if_empty(http, pool, presence, guild_id, vc.id).await?;
    }

    match posted {
        Err(e) if !has_code(&e, &JsonErrorCode::UnknownChannel) => Err(e.into()),
        _ => Ok(()),
    }
}

async fn track(
    pool: &PgPool,
    channel_id: ChannelId,
    owner: UserId,
    username: &str,
) -> Result<()> {
    ensure_user(pool, as_i64(owner.get()), username).await?;
    VoiceChannelRow::new(channel_id, owner).save(pool).await?;
    Ok(())
}

async fn post_panel(http: &Http, channel_id: ChannelId) -> serenity::Result<()> {
    let components = build_panel()
        .into_iter()
        .map(CreateComponent::ActionRow)
        .collect::<Vec<_>>();

    channel_id
        .widen()
        .send_message(
            http,
            CreateMessage::new()
                .content(
                    "**Voice channel controls** - use these buttons to manage your channel.",
                )
                .components(components),
        )
        .await?;

    Ok(())
}
