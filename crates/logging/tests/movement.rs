mod world;

use jiff::Timestamp;
use logging::queue::{Actor, Batch, Item};
use logging::{joins, voice};
use serde_json::{Value, json};
use serenity::all::{GuildId, Member, User, UserId, VoiceState};
use sqlx::PgPool;
use world::{GUILD, World};
use zayden_app::applications::Slot;
use zayden_app::config::LoggingSettingsRow;
use zayden_app::mod_log::{Choice, Editor, Source, choose};
use zayden_app::presence::VoiceMove;
use zayden_app::state::AppState;
use zayden_core::HandlerError;

const HOME: GuildId = GuildId::new(1);
const MEMBER: u64 = 50;
const ROLE: i64 = 90;
const LOBBY: i64 = 10;
const LOUNGE: i64 = 11;
const CATEGORY: i64 = 20;
/// 2026-01-01 00:00:00 UTC.
const NEW_YEAR: u64 = 1_767_225_600;
const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;

/// The id of an account that was made this long before the new year.
const fn aged(seconds: u64) -> u64 {
    ((NEW_YEAR - seconds) * 1_000 - 1_420_070_400_000) << 22
}

fn person(id: u64, bot: bool) -> Value {
    json!({ "id": id.to_string(), "username": "some_one", "avatar": null, "bot": bot })
}

fn member_json(id: u64, bot: bool) -> Value {
    json!({
        "user": person(id, bot),
        "guild_id": "1",
        "roles": [ROLE.to_string()],
        "joined_at": "2026-01-01T00:00:00Z",
        "deaf": false,
        "mute": false,
        "flags": 0,
    })
}

#[expect(
    clippy::expect_used,
    reason = "a free helper sits outside the #[test] items clippy.toml exempts"
)]
fn member(id: u64, bot: bool) -> Member {
    serde_json::from_value(member_json(id, bot)).expect("a member")
}

#[expect(
    clippy::expect_used,
    reason = "a free helper sits outside the #[test] items clippy.toml exempts"
)]
fn state(member: &Value) -> VoiceState {
    let state = json!({
        "guild_id": "1",
        "channel_id": null,
        "user_id": MEMBER.to_string(),
        "member": member,
        "session_id": "a",
        "deaf": false,
        "mute": false,
        "self_deaf": false,
        "self_mute": false,
        "self_video": false,
        "suppress": false,
        "request_to_speak_timestamp": null,
    });
    serde_json::from_value(state).expect("a voice state")
}

async fn log(pool: &PgPool, source: Source) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    choose(&mut conn, GUILD, Source::All, Choice::Channel(69)).await?;
    choose(&mut conn, GUILD, source, Choice::Channel(70)).await
}

async fn set(
    app: &AppState,
    change: impl FnOnce(&mut LoggingSettingsRow),
) -> sqlx::Result<()> {
    let by = Editor { user: 7, slot: Slot::Zayden };
    app.settings.logging.update(GUILD, by, change).await.map(|_| ())
}

/// The title and the text.
fn told(item: &Item) -> Option<(String, String)> {
    let embed = serde_json::to_value(item.entry.embed()).ok()?;
    let part = |name: &str| Some(embed.get(name)?.as_str()?.to_owned());
    Some((part("title")?, part("description")?))
}

async fn moved(
    app: &AppState,
    member: &Value,
    from: Option<i64>,
    to: Option<i64>,
) -> Result<Option<(String, String)>, HandlerError> {
    let user = MEMBER.cast_signed();
    let moved =
        VoiceMove { guild: GUILD, user, from, to, at: Timestamp::UNIX_EPOCH };
    let item = voice::moved(app, &moved, &state(member)).await?;
    Ok(item.as_ref().and_then(told))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_join_says_how_old_the_account_is(pool: PgPool) {
    let world = World::new(&pool).await;
    let app = &world.poster.app;
    assert_eq!(joins::joined(app, &member(MEMBER, false)).await.unwrap(), None);
    log(&pool, Source::Joins).await.unwrap();

    for (age, title, old) in [
        (0, "New account joined", "less than a minute"),
        (90, "New account joined", "1 minute"),
        (30 * HOUR, "New account joined", "1 day"),
        (7 * DAY - 1, "New account joined", "6 days"),
        (7 * DAY, "Member joined", "7 days"),
        (800 * DAY, "Member joined", "2 years"),
    ] {
        let id = aged(age);
        let item = joins::joined(app, &member(id, false)).await.unwrap().unwrap();
        let text = format!(
            "**Member:** some\\_one <@{id}> (`{id}`)\n\
             **Account made:** <t:{}:D>, {old} old",
            NEW_YEAR - age
        );
        assert_eq!(told(&item), Some((title.to_owned(), text)), "{age}");
        assert_eq!(item.source, Source::Joins);
        assert_eq!(item.by, Some(Actor { id: UserId::new(id), bot: Some(false) }));
        let at = item.entry.happened().unwrap().unix_timestamp();
        assert_eq!(at, NEW_YEAR.cast_signed());
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_server_picks_which_accounts_are_new(pool: PgPool) {
    let world = World::new(&pool).await;
    let app = &world.poster.app;
    log(&pool, Source::Joins).await.unwrap();
    let title = async |age, bot| {
        let item = joins::joined(app, &member(aged(age), bot)).await.unwrap();
        told(&item.unwrap()).unwrap().0
    };

    set(app, |row| row.young_account_days = 30).await.unwrap();
    assert_eq!(title(29 * DAY, false).await, "New account joined");
    assert_eq!(title(30 * DAY, false).await, "Member joined");
    assert_eq!(title(DAY, true).await, "Bot joined");

    set(app, |row| row.young_account_days = 0).await.unwrap();
    assert_eq!(title(0, false).await, "Member joined");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_leave_names_who_left(pool: PgPool) {
    let world = World::new(&pool).await;
    let app = &world.poster.app;
    let user: User = serde_json::from_value(person(MEMBER, false)).unwrap();
    assert_eq!(joins::left(app, HOME, &user).await.unwrap(), None);
    log(&pool, Source::Joins).await.unwrap();

    let item = joins::left(app, HOME, &user).await.unwrap().unwrap();

    let text = "**Member:** some\\_one <@50> (`50`)".to_owned();
    assert_eq!(told(&item), Some(("Member left".to_owned(), text)));
    assert!(item.entry.happened().is_some());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_voice_entry_says_where_the_member_went(pool: PgPool) {
    let world = World::new(&pool).await;
    let app = &world.poster.app;
    let someone = member_json(MEMBER, false);
    let (lobby, lounge) = (Some(LOBBY), Some(LOUNGE));
    assert_eq!(moved(app, &someone, None, lobby).await.unwrap(), None);
    log(&pool, Source::Voice).await.unwrap();

    let who = "**Member:** some\\_one <@50> (`50`)";
    for (from, to, title, places) in [
        (None, lobby, "Joined voice", "**Channel:** <#10> (`10`)"),
        (lobby, None, "Left voice", "**Channel:** <#10> (`10`)"),
        (
            lobby,
            lounge,
            "Switched voice channel",
            "**From:** <#10> (`10`)\n**To:** <#11> (`11`)",
        ),
    ] {
        let expected = (title.to_owned(), format!("{who}\n{places}"));
        assert_eq!(moved(app, &someone, from, to).await.unwrap(), Some(expected));
    }
    let muted = moved(app, &someone, lobby, lobby).await.unwrap();
    assert_eq!(muted, None, "they stayed where they were");
    assert_eq!(moved(app, &someone, None, None).await.unwrap(), None);

    let unnamed = moved(app, &Value::Null, None, lobby).await.unwrap().unwrap();
    assert!(unnamed.1.starts_with("**Member:** <@50> (`50`)\n"), "{unnamed:?}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_move_reaches_the_voice_channel_and_no_other(pool: PgPool) {
    let world = World::new(&pool).await;
    log(&pool, Source::Voice).await.unwrap();
    let user = MEMBER.cast_signed();
    let at = Timestamp::from_second(1_767_225_600).unwrap();
    let moved = VoiceMove { guild: GUILD, user, from: None, to: Some(LOBBY), at };
    let state = state(&member_json(MEMBER, false));
    let item = voice::moved(&world.poster.app, &moved, &state).await.unwrap();
    let happened = item.as_ref().and_then(|item| item.entry.happened()).unwrap();
    assert_eq!(happened.unix_timestamp(), at.as_second());
    let mut batch = Batch { items: item.into_iter().collect(), ..Batch::default() };

    world.poster.post(HOME, &mut batch).await.unwrap();

    let text = world.last_text().unwrap();
    assert!(text.ends_with("**Channel:** <#10> (`10`)"), "{text}");
    assert_eq!(world.posted(), [(70, vec!["Joined voice".to_owned()])]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn channels_that_are_left_out_stay_out_of_the_voice_log(pool: PgPool) {
    let world = World::new(&pool).await;
    let app = &world.poster.app;
    log(&pool, Source::Voice).await.unwrap();
    app.categories.sync_guild(GUILD, [(LOBBY, Some(CATEGORY)), (LOUNGE, None)]);
    let someone = member_json(MEMBER, false);
    let logged =
        async |from, to| moved(app, &someone, from, to).await.unwrap().is_some();
    let (lobby, lounge) = (Some(LOBBY), Some(LOUNGE));

    for ignored in [vec![LOBBY], vec![CATEGORY]] {
        set(app, |row| row.ignored_channel_ids = ignored).await.unwrap();
        assert!(!logged(None, lobby).await);
        assert!(!logged(lobby, None).await);
        assert!(logged(None, lounge).await);
        assert!(logged(lobby, lounge).await, "the lounge isn't left out");
        assert!(logged(lounge, lobby).await, "the lounge isn't left out");
    }

    set(app, |row| row.ignored_channel_ids = vec![CATEGORY, LOUNGE]).await.unwrap();
    assert!(!logged(lobby, lounge).await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn members_and_roles_that_are_left_out_stay_out_of_the_voice_log(
    pool: PgPool,
) {
    let world = World::new(&pool).await;
    let app = &world.poster.app;
    log(&pool, Source::Voice).await.unwrap();
    let someone = member_json(MEMBER, false);
    let logged =
        async || moved(app, &someone, None, Some(LOBBY)).await.unwrap().is_some();

    set(app, |row| row.ignored_role_ids = vec![ROLE + 1]).await.unwrap();
    assert!(logged().await);
    set(app, |row| row.ignored_role_ids = vec![ROLE + 1, ROLE]).await.unwrap();
    assert!(!logged().await);

    set(app, |row| {
        row.ignored_role_ids = Vec::new();
        row.ignored_user_ids = vec![MEMBER.cast_signed()];
    })
    .await
    .unwrap();
    assert!(!logged().await);
}
