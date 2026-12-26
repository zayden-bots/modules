//! A temp room can be taken over once its owner leaves it. A persistent channel
//! never changes owner.

use serenity::all::{ChannelId, UserId};
use sqlx::PgPool;
use temp_voice::{Result, TempVoiceError, VoiceChannelRow, actions};
use zayden_app::presence::Presence;

use crate::fake::{Call, Discord};
use crate::lifecycle::{GUILD, sit};

const ROOM: ChannelId = ChannelId::new(100);
const ELSEWHERE: ChannelId = ChannelId::new(101);
const OWNER: UserId = UserId::new(1);
const GUEST: UserId = UserId::new(10);

fn seated(owner: Option<ChannelId>, guest: Option<ChannelId>) -> Presence {
    let presence = Presence::new();
    sit(&presence, OWNER, owner);
    sit(&presence, GUEST, guest);
    presence
}

async fn claim(
    discord: &Discord,
    pool: &PgPool,
    presence: &Presence,
    row: VoiceChannelRow,
) -> Result<String> {
    row.clone().save(pool).await?;
    actions::claim(&discord.http, pool, presence, GUILD, ROOM, row, GUEST).await
}

async fn owner(pool: &PgPool) -> Option<UserId> {
    let row = VoiceChannelRow::get(pool, ROOM).await.ok()??;
    Some(row.owner_id())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_guest_takes_over_once_the_owner_has_left(pool: PgPool) {
    for left_for in [None, Some(ELSEWHERE)] {
        let discord = Discord::start().await;
        let presence = seated(left_for, Some(ROOM));

        claim(&discord, &pool, &presence, VoiceChannelRow::new(ROOM, OWNER))
            .await
            .unwrap();

        assert_eq!(owner(&pool).await, Some(GUEST));
        assert_eq!(discord.calls(), [
            Call::Permit { channel: ROOM.get(), user: GUEST.get() },
            Call::Revoke { channel: ROOM.get(), user: OWNER.get() },
        ]);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_room_is_not_claimed_while_its_owner_is_in_it(pool: PgPool) {
    let discord = Discord::start().await;
    let presence = seated(Some(ROOM), Some(ROOM));

    let result =
        claim(&discord, &pool, &presence, VoiceChannelRow::new(ROOM, OWNER)).await;

    assert!(matches!(result, Err(TempVoiceError::OwnerInChannel)));
    assert_eq!(owner(&pool).await, Some(OWNER));
    assert_eq!(discord.calls(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_room_is_not_claimed_from_outside(pool: PgPool) {
    let discord = Discord::start().await;

    for guest in [None, Some(ELSEWHERE)] {
        let presence = seated(None, guest);
        let result =
            claim(&discord, &pool, &presence, VoiceChannelRow::new(ROOM, OWNER))
                .await;
        assert!(matches!(result, Err(TempVoiceError::ClaimerNotInChannel)));
    }

    assert_eq!(owner(&pool).await, Some(OWNER));
    assert_eq!(discord.calls(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_persistent_channel_is_never_claimed(pool: PgPool) {
    let discord = Discord::start().await;

    for owner in [None, Some(ROOM)] {
        let presence = seated(owner, Some(ROOM));
        let row = VoiceChannelRow::new_persistent(ROOM, OWNER);
        let result = claim(&discord, &pool, &presence, row).await;
        assert!(matches!(result, Err(TempVoiceError::PersistentOwner)));
    }

    assert_eq!(owner(&pool).await, Some(OWNER));
    assert_eq!(discord.calls(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_persistent_channel_is_never_transferred(pool: PgPool) {
    let discord = Discord::start().await;
    let row = VoiceChannelRow::new_persistent(ROOM, OWNER);
    row.clone().save(&pool).await.unwrap();

    let result =
        actions::transfer(&discord.http, &pool, ROOM, row, OWNER, GUEST).await;

    assert!(matches!(result, Err(TempVoiceError::PersistentOwner)));
    assert_eq!(owner(&pool).await, Some(OWNER));
    assert_eq!(discord.calls(), []);
}
