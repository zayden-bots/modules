//! Kicking and blocking only disconnect people who are in the room itself.

use serenity::all::{ChannelId, UserId};
use sqlx::PgPool;
use temp_voice::{TempVoiceError, VoiceChannelRow, actions};
use zayden_app::presence::Presence;

use crate::fake::{Call, Discord};
use crate::lifecycle::{GUILD, sit};

const ROOM: ChannelId = ChannelId::new(100);
const ELSEWHERE: ChannelId = ChannelId::new(101);
const OWNER: UserId = UserId::new(1);
const TARGET: UserId = UserId::new(10);
const PERMIT: Call = Call::Permit { channel: ROOM.get(), user: TARGET.get() };
const DISCONNECT: Call = Call::Disconnect(TARGET.get());

const fn room() -> VoiceChannelRow {
    VoiceChannelRow::new(ROOM, OWNER)
}

fn target_in(channel: Option<ChannelId>) -> Presence {
    let presence = Presence::new();
    sit(&presence, TARGET, channel);
    presence
}

#[tokio::test]
async fn kick_disconnects_someone_in_the_room() {
    let discord = Discord::start().await;
    let presence = target_in(Some(ROOM));

    actions::kick(&discord.http, &presence, GUILD, &room(), OWNER, TARGET)
        .await
        .unwrap();

    assert_eq!(discord.calls(), [DISCONNECT]);
}

#[tokio::test]
async fn kick_leaves_people_outside_the_room_alone() {
    let discord = Discord::start().await;

    for channel in [Some(ELSEWHERE), None] {
        let presence = target_in(channel);
        let result =
            actions::kick(&discord.http, &presence, GUILD, &room(), OWNER, TARGET)
                .await;
        assert!(matches!(result, Err(TempVoiceError::TargetNotInChannel)));
    }

    assert_eq!(discord.calls(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn block_disconnects_someone_in_the_room(pool: PgPool) {
    let discord = Discord::start().await;
    let presence = target_in(Some(ROOM));

    actions::block(&discord.http, &pool, &presence, GUILD, room(), OWNER, TARGET)
        .await
        .unwrap();

    assert_eq!(discord.calls(), [PERMIT, DISCONNECT]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn block_bars_people_outside_the_room_without_disconnecting(pool: PgPool) {
    let discord = Discord::start().await;

    for channel in [Some(ELSEWHERE), None] {
        let presence = target_in(channel);
        actions::block(
            &discord.http,
            &pool,
            &presence,
            GUILD,
            room(),
            OWNER,
            TARGET,
        )
        .await
        .unwrap();
    }

    assert_eq!(discord.calls(), [PERMIT, PERMIT]);
}
