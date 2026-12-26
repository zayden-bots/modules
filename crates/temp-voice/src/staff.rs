use serenity::all::{GuildId, Http, Member, Permissions, RoleId};
use zayden_core::as_i64;

use crate::commands::has_manage_channels;

/// Whether the member has Manage Channels in the whole server.
pub async fn is_staff(
    http: &Http,
    guild_id: GuildId,
    member: &Member,
) -> serenity::Result<bool> {
    if !has_manage_channels(member.permissions) {
        return Ok(false);
    }
    if member.permissions.is_some_and(Permissions::administrator) {
        return Ok(true);
    }

    let everyone = guild_id.everyone_role();
    let roles = http.get_guild_roles(guild_id).await?;

    Ok(roles
        .iter()
        .filter(|role| role.id == everyone || member.roles.contains(&role.id))
        .any(|role| {
            role.permissions.manage_channels() || role.permissions.administrator()
        }))
}

/// Which channels someone may make persistent, or stop from being so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersistAccess {
    Any,
    /// One channel of their own per server.
    Own,
    None,
}

impl PersistAccess {
    /// For someone who isn't staff.
    #[must_use]
    pub fn by_role(member_roles: &[RoleId], allowed: &[i64]) -> Self {
        if member_roles.iter().any(|role| allowed.contains(&as_i64(role.get()))) {
            Self::Own
        } else {
            Self::None
        }
    }
}
