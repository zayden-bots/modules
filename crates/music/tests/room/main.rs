//! Which channel counts as somebody's own when music asks.

mod app;

use std::sync::Arc;

use app::app;
use async_trait::async_trait;
use contracts::{ContractError, Room, Rooms};
use jiff::Timestamp;
use music::permissions::{current_room, room_left_by};
use serenity::all::{ApplicationId, ChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::{AppKind, Slot};
use zayden_app::presence::Seat;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, CapabilityBuilder, Identity, as_i64};

const GUILD: GuildId = GuildId::new(1);
const BOT: UserId = UserId::new(100);
const OWNER: UserId = UserId::new(10);
const STRANGER: UserId = UserId::new(11);
const OWNED: ChannelId = ChannelId::new(50);
const PUBLIC: ChannelId = ChannelId::new(51);
const BROKEN: ChannelId = ChannelId::new(52);
const ME: Identity = Identity {
    application_id: ApplicationId::new(100),
    user_id: BOT,
    slot: Slot::Zayden,
    kind: AppKind::Default,
};

struct FakeRooms;

#[async_trait]
impl Rooms for FakeRooms {
    async fn room(
        &self,
        _pool: &PgPool,
        channel: ChannelId,
    ) -> Result<Option<Room>, ContractError> {
        match channel {
            OWNED => Ok(Some(Room { owner: OWNER, trusted: Vec::new() })),
            BROKEN => Err(ContractError::Db(sqlx::Error::PoolClosed)),
            _ => Ok(None),
        }
    }
}

fn with_rooms(app: &Arc<AppState>) -> Capabilities {
    let mut caps = CapabilityBuilder::new();
    caps.offer::<dyn Rooms>("temp_voice", Arc::new(FakeRooms));
    caps.build(Arc::clone(app))
}

fn seat(app: &AppState, user: UserId, channel: ChannelId) {
    let channel = as_i64(channel.get());
    app.presence.update(
        as_i64(GUILD.get()),
        as_i64(user.get()),
        Some(Seat { channel, deafened: false, bot: user == BOT }),
        Timestamp::now(),
    );
}

fn seat_bot(app: &AppState, channel: ChannelId) {
    seat(app, BOT, channel);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_room_is_the_one_the_bot_sits_in(pool: PgPool) {
    let app = app(&pool);
    let caps = with_rooms(&app);
    assert_eq!(current_room(&app, &caps, ME, GUILD).await, None);

    seat_bot(&app, OWNED);
    let room = current_room(&app, &caps, ME, GUILD).await.unwrap();
    assert_eq!(room.owner, OWNER);

    seat_bot(&app, PUBLIC);
    assert_eq!(current_room(&app, &caps, ME, GUILD).await, None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_error_or_a_missing_module_counts_as_no_room(pool: PgPool) {
    let app = app(&pool);

    seat_bot(&app, BROKEN);
    assert_eq!(current_room(&app, &with_rooms(&app), ME, GUILD).await, None);

    seat_bot(&app, OWNED);
    let none = Capabilities::empty(Arc::clone(&app));
    assert_eq!(current_room(&app, &none, ME, GUILD).await, None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_room_is_left_only_by_someone_elsewhere(pool: PgPool) {
    let app = app(&pool);
    let caps = with_rooms(&app);
    let owner_left =
        async || room_left_by(&app, &caps, ME, GUILD, STRANGER).await.is_some();

    seat(&app, STRANGER, PUBLIC);
    assert!(!owner_left().await, "the bot is in no channel");

    seat_bot(&app, OWNED);
    assert!(!owner_left().await, "nobody listens there");

    seat(&app, OWNER, OWNED);
    assert!(owner_left().await);

    seat(&app, STRANGER, OWNED);
    assert!(!owner_left().await, "the bot stays where it is");

    seat_bot(&app, PUBLIC);
    assert!(!owner_left().await, "nobody owns that channel");
}
