use serenity::all::{GuildId, Http, Member, Role, RoleId, UserId};

use crate::error::Result;

#[must_use]
pub const fn below(role_position: i16, ceiling: i16) -> bool {
    role_position < ceiling
}

fn highest(
    member_roles: &[RoleId],
    position_of: impl Fn(RoleId) -> Option<i16>,
) -> Option<i16> {
    member_roles.iter().filter_map(|&id| position_of(id)).max()
}

pub async fn assignable(
    http: &Http,
    guild_id: GuildId,
    bot_user: UserId,
    invoker: &Member,
    role: &Role,
    owner_id: UserId,
) -> Result<bool> {
    let guild_roles = http.get_guild_roles(guild_id).await?;
    let bot = http.get_member(guild_id, bot_user).await?;
    let position_of = |id: RoleId| guild_roles.get(&id).map(|role| role.position);
    let position = position_of(role.id).unwrap_or(role.position);
    let under = |member: &Member| {
        highest(&member.roles, position_of).is_some_and(|top| below(position, top))
    };
    Ok(under(&bot) && (invoker.user.id == owner_id || under(invoker)))
}
