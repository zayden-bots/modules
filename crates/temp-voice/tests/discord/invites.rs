use contracts::privacy::DIRECT_MESSAGES;
use serenity::all::{ChannelId, UserId};
use sqlx::PgPool;
use temp_voice::{VoiceChannelRow, actions};
use zayden_app::privacy;

use crate::fake::{Call, DM_CHANNEL, Discord};

const ROOM: ChannelId = ChannelId::new(100);
const OWNER: UserId = UserId::new(1);
const GUEST: UserId = UserId::new(10);
const PERMIT: Call = Call::Permit { channel: ROOM.get(), user: GUEST.get() };

const fn room() -> VoiceChannelRow {
    VoiceChannelRow::new(ROOM, OWNER)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_invite_arrives_as_a_direct_message(pool: PgPool) {
    let discord = Discord::start().await;

    let answer = actions::invite(&discord.http, &pool, ROOM, &room(), OWNER, GUEST)
        .await
        .unwrap();

    assert_eq!(discord.calls(), [PERMIT, Call::OpenDm, Call::Post(DM_CHANNEL)]);
    assert_eq!(answer, "Sent invite to user.");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn someone_who_opted_out_is_let_in_but_not_messaged(pool: PgPool) {
    let discord = Discord::start().await;
    let mut conn = pool.acquire().await.unwrap();
    privacy::set(&mut conn, 10, &[(DIRECT_MESSAGES.key, false)]).await.unwrap();

    let answer = actions::invite(&discord.http, &pool, ROOM, &room(), OWNER, GUEST)
        .await
        .unwrap();

    assert_eq!(discord.calls(), [PERMIT]);
    assert!(answer.contains("direct message"));
}
