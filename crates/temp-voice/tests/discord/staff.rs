//! Staff have Manage Channels in the whole server, not just in a room of their own.

use serde_json::json;
use serenity::all::{Member, Permissions};
use temp_voice::staff::is_staff;

use crate::fake::{Call, Discord};
use crate::lifecycle::GUILD;

const ROLE: u64 = 200;
const OTHER_ROLE: u64 = 201;

/// Someone holding `ROLE`, as Discord sends them along with a command.
fn member(permissions: Permissions) -> serde_json::Result<Member> {
    serde_json::from_value(json!({
        "user": { "id": "10", "username": "user10", "avatar": null },
        "roles": [ROLE.to_string()],
        "permissions": permissions.bits().to_string(),
        "joined_at": "2026-01-01T00:00:00Z",
        "deaf": false,
        "mute": false,
        "flags": 0
    }))
}

#[tokio::test]
async fn a_room_owner_is_not_staff_because_of_their_room() {
    let discord = Discord::start().await;
    discord.add_role(GUILD.get(), Permissions::CONNECT);
    discord.add_role(ROLE, Permissions::SPEAK);
    discord.add_role(OTHER_ROLE, Permissions::MANAGE_CHANNELS);

    let in_their_room = member(Permissions::MANAGE_CHANNELS).unwrap();

    assert!(!is_staff(&discord.http, GUILD, &in_their_room).await.unwrap());
    assert_eq!(discord.calls(), [Call::Roles]);
}

#[tokio::test]
async fn a_role_with_manage_channels_makes_staff() {
    for role in [ROLE, GUILD.get()] {
        let discord = Discord::start().await;
        discord.add_role(role, Permissions::MANAGE_CHANNELS);

        let member = member(Permissions::MANAGE_CHANNELS).unwrap();

        assert!(is_staff(&discord.http, GUILD, &member).await.unwrap(), "{role}");
    }
}

#[tokio::test]
async fn admins_and_plain_members_need_no_lookup() {
    let discord = Discord::start().await;

    let admin = member(Permissions::all()).unwrap();
    let plain = member(Permissions::CONNECT).unwrap();

    assert!(is_staff(&discord.http, GUILD, &admin).await.unwrap());
    assert!(!is_staff(&discord.http, GUILD, &plain).await.unwrap());
    assert_eq!(discord.calls(), []);
}
