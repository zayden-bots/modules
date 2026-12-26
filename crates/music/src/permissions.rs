use std::collections::HashSet;
use std::hash::BuildHasher;

use contracts::{Room, Rooms};
use serenity::all::{GuildId, Member, Permissions, RoleId, UserId};
use tracing::warn;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, Identity, Scope, as_u64};

use crate::error::{MusicError, Result};
use crate::voice;

fn is_dj(member_roles: &[RoleId], dj_role_id: i64) -> bool {
    member_roles.contains(&RoleId::new(as_u64(dj_role_id)))
}

#[must_use]
pub fn is_privileged(
    member_roles: &[RoleId],
    member_permissions: Option<Permissions>,
    dj_role_id: Option<i64>,
) -> bool {
    if member_permissions.is_some_and(Permissions::manage_guild) {
        return true;
    }

    dj_role_id.is_none_or(|id| is_dj(member_roles, id))
}

/// Who may change the queue or playback for everyone. In a member-owned channel a
/// missing DJ role does not make everyone a DJ.
#[must_use]
pub fn may_control(
    user: UserId,
    member_roles: &[RoleId],
    member_permissions: Option<Permissions>,
    dj_role_id: Option<i64>,
    room: Option<&Room>,
) -> bool {
    let Some(room) = room else {
        return is_privileged(member_roles, member_permissions, dj_role_id);
    };

    room.is_run_by(user)
        || member_permissions.is_some_and(Permissions::manage_guild)
        || dj_role_id.is_some_and(|id| is_dj(member_roles, id))
}

pub(crate) fn require_control(
    user: UserId,
    member: Option<&Member>,
    dj_role_id: Option<i64>,
    room: Option<&Room>,
) -> Result<()> {
    let allowed = may_control(
        user,
        member.map_or(&[], |m| m.roles.as_slice()),
        member.and_then(|m| m.permissions),
        dj_role_id,
        room,
    );

    if allowed {
        Ok(())
    } else if room.is_some() {
        Err(MusicError::NotRoomHost)
    } else {
        Err(MusicError::NotPrivileged)
    }
}

/// The member-owned channel the bot is in, if it is one. An error counts as "nobody
/// owns it", which leaves the server's usual rule.
pub async fn current_room(
    app: &AppState,
    caps: &Capabilities,
    me: Identity,
    guild_id: GuildId,
) -> Option<Room> {
    let channel = voice::channel_of(&app.presence, guild_id, me.user_id)?;
    let rooms = caps.get::<dyn Rooms>(Scope::new(Some(guild_id), me.slot)).await?;

    rooms.room(&app.db, channel).await.unwrap_or_else(|e| {
        warn!(error = %e, %guild_id, %channel, "failed to read who owns the channel");
        None
    })
}

/// The member-owned channel the bot would leave, with people still in it, when this
/// person plays something from another channel.
pub async fn room_left_by(
    app: &AppState,
    caps: &Capabilities,
    me: Identity,
    guild_id: GuildId,
    user: UserId,
) -> Option<Room> {
    let from = voice::channel_of(&app.presence, guild_id, me.user_id)?;
    let to = voice::channel_of(&app.presence, guild_id, user)?;
    if from == to || voice::humans(&app.presence, guild_id, from).is_empty() {
        return None;
    }

    current_room(app, caps, me, guild_id).await
}

#[must_use]
pub const fn can_manage_track(
    privileged: bool,
    requester: UserId,
    invoker: UserId,
) -> bool {
    privileged || requester.get() == invoker.get()
}

/// Votes of people who left the channel don't count.
#[must_use]
pub fn votes_present<S: BuildHasher>(
    votes: &HashSet<UserId, S>,
    listeners: &HashSet<UserId, S>,
) -> usize {
    votes.intersection(listeners).count()
}

#[must_use]
pub fn vote_threshold(non_bot_listeners: usize) -> usize {
    non_bot_listeners.div_ceil(2).max(1)
}
