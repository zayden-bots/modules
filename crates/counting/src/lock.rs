use serenity::all::{
    Channel,
    ChannelId,
    GuildId,
    Http,
    PermissionOverwrite,
    PermissionOverwriteType,
    Permissions,
    UserId,
};

use crate::error::Result;

pub const LOCKED: Permissions =
    Permissions::SEND_MESSAGES.union(Permissions::SEND_MESSAGES_IN_THREADS);
pub const BOT_KEEPS: Permissions =
    Permissions::SEND_MESSAGES.union(Permissions::VIEW_CHANNEL);

#[must_use]
pub const fn locked(
    allow: Permissions,
    deny: Permissions,
) -> (Permissions, Permissions) {
    (allow.difference(LOCKED), deny.union(LOCKED))
}

#[must_use]
pub const fn unlocked(
    allow: Permissions,
    deny: Permissions,
) -> (Permissions, Permissions) {
    (allow, deny.difference(LOCKED))
}

#[must_use]
pub const fn bot_allowed(
    allow: Permissions,
    deny: Permissions,
) -> (Permissions, Permissions) {
    (allow.union(BOT_KEEPS), deny.difference(BOT_KEEPS))
}

async fn overwrites(
    http: &Http,
    channel_id: ChannelId,
) -> Result<Vec<PermissionOverwrite>> {
    let channel = http.get_channel(channel_id.widen()).await?;
    Ok(Channel::guild(channel)
        .map_or_else(Vec::new, |channel| channel.permission_overwrites.to_vec()))
}

fn current(
    overwrites: &[PermissionOverwrite],
    kind: PermissionOverwriteType,
) -> (Permissions, Permissions) {
    overwrites
        .iter()
        .find(|overwrite| overwrite.kind == kind)
        .map_or((Permissions::empty(), Permissions::empty()), |overwrite| {
            (overwrite.allow, overwrite.deny)
        })
}

async fn put(
    http: &Http,
    channel_id: ChannelId,
    kind: PermissionOverwriteType,
    (allow, deny): (Permissions, Permissions),
    reason: &str,
) -> Result<()> {
    channel_id
        .create_permission(
            http,
            PermissionOverwrite { allow, deny, kind },
            Some(reason),
        )
        .await?;
    Ok(())
}

pub async fn lock(
    http: &Http,
    guild_id: GuildId,
    channel_id: ChannelId,
    bot_user: UserId,
    reason: &str,
) -> Result<()> {
    let existing = overwrites(http, channel_id).await?;
    let bot = PermissionOverwriteType::Member(bot_user);
    let (allow, deny) = current(&existing, bot);
    put(http, channel_id, bot, bot_allowed(allow, deny), reason).await?;
    let everyone = PermissionOverwriteType::Role(guild_id.everyone_role());
    let (allow, deny) = current(&existing, everyone);
    put(http, channel_id, everyone, locked(allow, deny), reason).await
}

pub async fn unlock(
    http: &Http,
    guild_id: GuildId,
    channel_id: ChannelId,
    reason: &str,
) -> Result<bool> {
    let existing = overwrites(http, channel_id).await?;
    let everyone = PermissionOverwriteType::Role(guild_id.everyone_role());
    let (allow, deny) = current(&existing, everyone);
    if !deny.intersects(LOCKED) {
        return Ok(false);
    }
    put(http, channel_id, everyone, unlocked(allow, deny), reason).await?;
    Ok(true)
}
