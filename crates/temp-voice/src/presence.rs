use serenity::all::{ChannelId, GuildId, UserId};
use zayden_app::presence::Presence;
use zayden_core::{as_i64, as_u64};

#[must_use]
pub fn channel_of(
    presence: &Presence,
    guild_id: GuildId,
    user_id: UserId,
) -> Option<ChannelId> {
    presence
        .channel_of(as_i64(guild_id.get()), as_i64(user_id.get()))
        .map(|id| ChannelId::new(as_u64(id)))
}

#[must_use]
pub fn occupants(
    presence: &Presence,
    guild_id: GuildId,
    channel_id: ChannelId,
) -> Vec<UserId> {
    presence
        .occupants(as_i64(guild_id.get()), as_i64(channel_id.get()))
        .into_iter()
        .map(|id| UserId::new(as_u64(id)))
        .collect()
}
