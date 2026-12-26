//! What happens to a temp channel when voice changes overlap.

use std::sync::Arc;

use jiff::Timestamp;
use serde_json::json;
use serenity::all::{ChannelId, GuildId, UserId, VoiceState};
use sqlx::PgPool;
use temp_voice::events::voice_state_update::{
    channel_creator,
    channel_deleter,
    is_abandoned,
    is_waiting,
};
use temp_voice::{Result, VoiceChannelRow};
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_app::presence::{Presence, Seat, VoiceMove};
use zayden_app::state::AppState;
use zayden_core::{Capabilities, as_i64};

use crate::app::app;
use crate::fake::{CATEGORY, Call, Discord, FIRST_CHANNEL, member_json};

pub(crate) const GUILD: GuildId = GuildId::new(1);
const MEMBER: UserId = UserId::new(10);
const OTHER: UserId = UserId::new(11);
const CREATOR: ChannelId = ChannelId::new(60);
const ROOM: ChannelId = ChannelId::new(FIRST_CHANNEL);
const SECOND_ROOM: ChannelId = ChannelId::new(FIRST_CHANNEL + 1);

pub(crate) fn sit(
    presence: &Presence,
    user: UserId,
    channel: Option<ChannelId>,
) -> VoiceMove {
    let seat = channel.map(|channel| Seat {
        channel: as_i64(channel.get()),
        deafened: false,
        bot: false,
    });
    presence.update(as_i64(GUILD.get()), as_i64(user.get()), seat, Timestamp::now())
}

struct Server {
    app: Arc<AppState>,
    discord: Discord,
}

#[expect(
    clippy::unwrap_used,
    reason = "these helpers sit outside the #[test] items clippy.toml exempts"
)]
impl Server {
    async fn start(pool: &PgPool) -> Self {
        let guild = as_i64(GUILD.get());
        ensure_guild(pool, guild).await.unwrap();
        sqlx::query!(
            "INSERT INTO temp_voice_settings
                 (guild_id, temp_voice_category, temp_voice_creator_channel)
             VALUES ($1, $2, $3)",
            guild,
            as_i64(CATEGORY),
            as_i64(CREATOR.get())
        )
        .execute(pool)
        .await
        .unwrap();
        Self { app: app(pool), discord: Discord::start().await }
    }

    async fn switch_off(&self) {
        sqlx::query!(
            "INSERT INTO guild_slot_modules (guild_id, slot, module, enabled)
             VALUES ($1, $2, 'temp_voice', FALSE)",
            as_i64(GUILD.get()),
            Slot::Zayden.as_str()
        )
        .execute(&self.app.db)
        .await
        .unwrap();
    }

    fn sit(&self, user: UserId, channel: Option<ChannelId>) -> VoiceMove {
        sit(&self.app.presence, user, channel)
    }

    async fn create(&self, moved: VoiceMove) -> Result<()> {
        let joined: VoiceState = serde_json::from_value(json!({
            "guild_id": GUILD.to_string(),
            "channel_id": moved.to.map(|channel| channel.to_string()),
            "user_id": moved.user.to_string(),
            "member": member_json(MEMBER.get()),
            "session_id": "session",
            "deaf": false,
            "mute": false,
            "self_deaf": false,
            "self_mute": false,
            "self_video": false,
            "suppress": false,
            "request_to_speak_timestamp": null
        }))
        .unwrap();

        channel_creator(
            &self.discord.http,
            &self.app,
            &Capabilities::empty(Arc::clone(&self.app)),
            Slot::Zayden,
            &moved,
            &joined,
        )
        .await
    }

    async fn delete(&self, moved: VoiceMove) -> Result<()> {
        channel_deleter(&self.discord.http, &self.app.db, &self.app.presence, &moved)
            .await
    }

    async fn tracks(&self, channel: ChannelId) -> bool {
        VoiceChannelRow::get(&self.app.db, channel).await.unwrap().is_some()
    }

    /// A channel that `MEMBER` owns and sits in.
    async fn occupied_room(&self) {
        VoiceChannelRow::new(ROOM, MEMBER).save(&self.app.db).await.unwrap();
        self.sit(MEMBER, Some(ROOM));
    }
}

#[test]
fn only_a_member_still_in_the_creator_channel_is_waiting() {
    let presence = Presence::new();
    assert!(!is_waiting(&presence, GUILD, MEMBER, CREATOR));

    sit(&presence, MEMBER, Some(CREATOR));
    assert!(is_waiting(&presence, GUILD, MEMBER, CREATOR));
    assert!(!is_waiting(&presence, GUILD, OTHER, CREATOR));

    sit(&presence, MEMBER, Some(ROOM));
    assert!(!is_waiting(&presence, GUILD, MEMBER, CREATOR));
}

#[test]
fn a_new_channel_is_abandoned_only_while_nobody_is_in_it() {
    let presence = Presence::new();
    sit(&presence, MEMBER, Some(CREATOR));
    assert!(is_abandoned(&presence, GUILD, ROOM));

    sit(&presence, MEMBER, Some(ROOM));
    assert!(!is_abandoned(&presence, GUILD, ROOM));

    sit(&presence, OTHER, Some(ROOM));
    sit(&presence, MEMBER, None);
    assert!(!is_abandoned(&presence, GUILD, ROOM));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn joining_the_creator_channel_opens_a_tracked_room(pool: PgPool) {
    let server = Server::start(&pool).await;
    let presence = Arc::clone(&server.app.presence);
    server.discord.watch(move |call| {
        if matches!(call, Call::Move { .. }) {
            sit(&presence, MEMBER, Some(ROOM));
        }
    });

    let joined = server.sit(MEMBER, Some(CREATOR));
    server.create(joined).await.unwrap();

    assert_eq!(server.discord.calls(), [
        Call::Look(CREATOR.get()),
        Call::Create,
        Call::Move { user: MEMBER.get(), channel: ROOM.get() },
        Call::Post(ROOM.get()),
    ]);
    let row = VoiceChannelRow::get(&pool, ROOM).await.unwrap().unwrap();
    assert!(row.is_owner(MEMBER));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_mute_in_the_creator_channel_opens_nothing(pool: PgPool) {
    let server = Server::start(&pool).await;
    server.sit(MEMBER, Some(CREATOR));

    let muted = server.sit(MEMBER, Some(CREATOR));
    server.create(muted).await.unwrap();

    assert_eq!(server.discord.calls(), Vec::<Call>::new());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn leaving_before_the_channel_exists_opens_nothing(pool: PgPool) {
    let server = Server::start(&pool).await;
    let joined = server.sit(MEMBER, Some(CREATOR));
    server.sit(MEMBER, None);

    server.create(joined).await.unwrap();

    assert_eq!(server.discord.calls(), [Call::Look(CREATOR.get())]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn leaving_while_the_channel_is_created_removes_it(pool: PgPool) {
    let server = Server::start(&pool).await;
    let presence = Arc::clone(&server.app.presence);
    server.discord.watch(move |call| {
        if call == Call::Create {
            sit(&presence, MEMBER, None);
        }
    });

    let joined = server.sit(MEMBER, Some(CREATOR));
    server.create(joined).await.unwrap();

    assert_eq!(server.discord.calls(), [
        Call::Look(CREATOR.get()),
        Call::Create,
        Call::Delete(ROOM.get()),
    ]);
    assert!(!server.tracks(ROOM).await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn leaving_before_the_room_is_saved_still_removes_it(pool: PgPool) {
    let server = Server::start(&pool).await;
    let presence = Arc::clone(&server.app.presence);
    server.discord.watch(move |call| {
        if matches!(call, Call::Move { .. }) {
            sit(&presence, MEMBER, Some(ROOM));
            sit(&presence, MEMBER, None);
        }
    });

    let joined = server.sit(MEMBER, Some(CREATOR));
    server.create(joined).await.unwrap();

    assert_eq!(server.discord.deleted(), [ROOM.get()]);
    assert!(!server.tracks(ROOM).await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_move_reported_late_keeps_the_room(pool: PgPool) {
    let server = Server::start(&pool).await;
    let presence = Arc::clone(&server.app.presence);
    let joined = server.sit(MEMBER, Some(CREATOR));

    let (created, ()) = tokio::join!(server.create(joined), async move {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        sit(&presence, MEMBER, Some(ROOM));
    });
    created.unwrap();

    assert_eq!(server.discord.deleted(), Vec::<u64>::new());
    assert!(server.tracks(ROOM).await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn joining_twice_quickly_leaves_one_room(pool: PgPool) {
    let server = Server::start(&pool).await;
    let presence = Arc::clone(&server.app.presence);
    let mut moves = 0;
    server.discord.watch(move |call| {
        if let Call::Move { channel, .. } = call {
            moves += 1;
            if moves == 2 {
                sit(&presence, MEMBER, Some(ChannelId::new(channel)));
            }
        }
    });

    let first = server.sit(MEMBER, Some(CREATOR));
    server.sit(MEMBER, None);
    let second = server.sit(MEMBER, Some(CREATOR));
    let (first, second) = tokio::join!(server.create(first), server.create(second));
    first.unwrap();
    second.unwrap();

    let seat = server
        .app
        .presence
        .channel_of(as_i64(GUILD.get()), as_i64(MEMBER.get()))
        .unwrap();
    let (kept, dropped) = if seat == as_i64(ROOM.get()) {
        (ROOM, SECOND_ROOM)
    } else {
        (SECOND_ROOM, ROOM)
    };
    assert_eq!(server.discord.deleted(), [dropped.get()]);
    assert!(server.tracks(kept).await);
    assert!(!server.tracks(dropped).await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_member_who_cannot_be_moved_leaves_no_channel(pool: PgPool) {
    let server = Server::start(&pool).await;
    server.discord.fail("move", 403, 50013);

    let joined = server.sit(MEMBER, Some(CREATOR));
    server.create(joined).await.unwrap_err();

    assert_eq!(server.discord.deleted(), [ROOM.get()]);
    assert!(!server.tracks(ROOM).await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_switched_off_module_opens_nothing_but_still_cleans_up(pool: PgPool) {
    let server = Server::start(&pool).await;
    server.occupied_room().await;
    server.switch_off().await;

    let joined = server.sit(OTHER, Some(CREATOR));
    server.create(joined).await.unwrap();
    assert_eq!(server.discord.calls(), Vec::<Call>::new());

    let left = server.sit(MEMBER, None);
    server.delete(left).await.unwrap();
    assert_eq!(server.discord.deleted(), [ROOM.get()]);
    assert!(!server.tracks(ROOM).await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_room_stays_while_someone_is_left(pool: PgPool) {
    let server = Server::start(&pool).await;
    server.occupied_room().await;
    server.sit(OTHER, Some(ROOM));

    let left = server.sit(MEMBER, None);
    server.delete(left).await.unwrap();

    assert_eq!(server.discord.calls(), Vec::<Call>::new());
    assert!(server.tracks(ROOM).await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn someone_joining_during_the_cleanup_keeps_the_room(pool: PgPool) {
    let server = Server::start(&pool).await;
    server.occupied_room().await;
    let presence = Arc::clone(&server.app.presence);
    server.discord.watch(move |call| {
        if matches!(call, Call::Look(_)) {
            sit(&presence, OTHER, Some(ROOM));
        }
    });

    let left = server.sit(MEMBER, None);
    server.delete(left).await.unwrap();

    assert_eq!(server.discord.calls(), [Call::Look(ROOM.get())]);
    assert!(server.tracks(ROOM).await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_mute_is_not_a_departure(pool: PgPool) {
    let server = Server::start(&pool).await;
    server.occupied_room().await;

    let muted = server.sit(MEMBER, Some(ROOM));
    server.sit(MEMBER, None);
    server.delete(muted).await.unwrap();

    assert_eq!(server.discord.calls(), Vec::<Call>::new());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_room_deleted_by_hand_is_forgotten(pool: PgPool) {
    let server = Server::start(&pool).await;
    server.occupied_room().await;
    server.discord.fail("look", 404, 10003);

    let left = server.sit(MEMBER, None);
    server.delete(left).await.unwrap();

    assert!(!server.tracks(ROOM).await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_room_discord_refuses_to_delete_stays_tracked(pool: PgPool) {
    let server = Server::start(&pool).await;
    server.occupied_room().await;
    server.discord.fail("delete", 403, 50013);

    let left = server.sit(MEMBER, None);
    server.delete(left).await.unwrap_err();

    assert!(server.tracks(ROOM).await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_persistent_room_survives_its_last_guest(pool: PgPool) {
    let server = Server::start(&pool).await;
    VoiceChannelRow::new_persistent(ROOM, MEMBER).save(&pool).await.unwrap();
    server.sit(MEMBER, Some(ROOM));

    let left = server.sit(MEMBER, None);
    server.delete(left).await.unwrap();

    assert_eq!(server.discord.calls(), Vec::<Call>::new());
    assert!(server.tracks(ROOM).await);
}
