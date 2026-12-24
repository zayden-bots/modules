use contracts::Rooms;
use serenity::all::{ChannelId, UserId};
use sqlx::PgPool;
use temp_voice::{OwnedRooms, VoiceChannelRow};

const CHANNEL: ChannelId = ChannelId::new(100);
const OWNER: UserId = UserId::new(1);
const FRIEND: UserId = UserId::new(2);
const SECOND_FRIEND: UserId = UserId::new(3);
const STRANGER: UserId = UserId::new(4);

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_untracked_channel_is_no_room(pool: PgPool) {
    assert_eq!(OwnedRooms.room(&pool, CHANNEL).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_persistent_channel_is_no_room(pool: PgPool) {
    VoiceChannelRow::new_persistent(CHANNEL, OWNER).save(&pool).await.unwrap();

    assert_eq!(OwnedRooms.room(&pool, CHANNEL).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_room_is_run_by_its_owner_and_trusted_people(pool: PgPool) {
    let mut row = VoiceChannelRow::new(CHANNEL, OWNER);
    row.trust(FRIEND);
    row.save(&pool).await.unwrap();

    let room = OwnedRooms.room(&pool, CHANNEL).await.unwrap().unwrap();
    assert_eq!(room.owner, OWNER);
    assert_eq!(room.trusted, [FRIEND]);
    assert!(room.is_run_by(OWNER));
    assert!(room.is_run_by(FRIEND));
    assert!(!room.is_run_by(STRANGER));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn trusting_a_second_person_keeps_the_first(pool: PgPool) {
    let mut row = VoiceChannelRow::new(CHANNEL, OWNER);
    row.trust(FRIEND);
    row.save(&pool).await.unwrap();

    let mut row = VoiceChannelRow::get(&pool, CHANNEL).await.unwrap().unwrap();
    row.trust(SECOND_FRIEND);
    row.trust(SECOND_FRIEND);
    row.save(&pool).await.unwrap();

    let room = OwnedRooms.room(&pool, CHANNEL).await.unwrap().unwrap();
    assert!(room.is_run_by(FRIEND));
    assert!(room.is_run_by(SECOND_FRIEND));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_person_who_is_no_longer_trusted_leaves_the_room(pool: PgPool) {
    let mut row = VoiceChannelRow::new(CHANNEL, OWNER);
    row.trust(FRIEND);
    row.trust(SECOND_FRIEND);
    row.save(&pool).await.unwrap();

    let mut row = VoiceChannelRow::get(&pool, CHANNEL).await.unwrap().unwrap();
    row.untrust(FRIEND);
    row.save(&pool).await.unwrap();

    let room = OwnedRooms.room(&pool, CHANNEL).await.unwrap().unwrap();
    assert_eq!(room.trusted, [SECOND_FRIEND]);
}
