mod world;

use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use logging::messages::{Buffer, Happened, MOST_WAITING, Recorder, What};
use serde_json::{Value, json};
use serenity::all::{Event, GuildId, UserId};
use sqlx::PgPool;
use world::{GUILD, MARIA, OTHER_BOT, World, ZAYDEN};
use zayden_app::applications::Slot;
use zayden_app::categories::Categories;
use zayden_app::config::LoggingSettingsRow;
use zayden_app::entitlement::{EntitlementScope, Tier};
use zayden_app::guilds::GuildOwner;
use zayden_app::logged_messages::read;
use zayden_app::mod_log::{Channels, Choice, Editor, Source, choose};

const HOME: GuildId = GuildId::new(1);
const AWAY: u64 = 2;
const MEMBER: u64 = 50;
const OWNER: u64 = 60;
const ROLE: i64 = 90;
const CHANNEL: i64 = 10;
const THREAD: i64 = 11;
const CATEGORY: i64 = 20;
const LOG: i64 = 70;
/// 2026-01-01 00:00:00 UTC.
const NEW_YEAR: u64 = 1_767_225_600;

const fn message_id(number: u64) -> u64 {
    ((NEW_YEAR * 1_000 - 1_420_070_400_000) << 22) + number
}

fn message(number: u64, by: u64, text: &str) -> Value {
    json!({
        "id": message_id(number).to_string(),
        "guild_id": "1",
        "channel_id": CHANNEL.to_string(),
        "author": {
            "id": by.to_string(),
            "username": "some_one",
            "avatar": null,
            "bot": by >= ZAYDEN,
        },
        "member": { "roles": [ROLE.to_string()], "deaf": false, "mute": false },
        "content": text,
        "timestamp": "2026-01-01T00:00:00Z",
        "edited_timestamp": null,
        "tts": false,
        "mention_everyone": false,
        "mentions": [],
        "mention_roles": [],
        "attachments": [],
        "embeds": [],
        "pinned": false,
        "type": 0
    })
}

fn with(mut message: Value, changes: &Value) -> Value {
    for (key, value) in changes.as_object().into_iter().flatten() {
        if let Some(fields) = message.as_object_mut() {
            fields.insert(key.clone(), value.clone());
        }
    }
    message
}

#[expect(
    clippy::expect_used,
    reason = "a free helper sits outside the #[test] items clippy.toml exempts"
)]
fn event(name: &str, data: &Value) -> Event {
    let event = json!({ "op": 0, "s": 1, "t": name, "d": data });
    serde_json::from_value(event).expect("an event")
}

fn categories() -> Categories {
    let categories = Categories::new();
    let channels = [(CHANNEL, Some(CATEGORY)), (THREAD, Some(CHANNEL))];
    categories.sync_guild(GUILD, channels);
    categories
}

fn seen(name: &str, data: &Value) -> Option<Happened> {
    Happened::from_event(&event(name, data), UserId::new(ZAYDEN), &categories())
}

fn sent(message: &Value) -> Option<Happened> {
    seen("MESSAGE_CREATE", message)
}

fn changed(message: &Value) -> Option<Happened> {
    seen("MESSAGE_UPDATE", message)
}

fn edited(message: Value) -> Option<Happened> {
    let now = Timestamp::now().to_string();
    changed(&with(message, &json!({ "edited_timestamp": now })))
}

fn deleted(number: u64) -> Option<Happened> {
    seen(
        "MESSAGE_DELETE",
        &json!({
            "id": message_id(number).to_string(),
            "guild_id": "1",
            "channel_id": CHANNEL.to_string(),
        }),
    )
}

fn deleted_together(numbers: impl Iterator<Item = u64>) -> Option<Happened> {
    let ids: Vec<_> = numbers.map(|it| message_id(it).to_string()).collect();
    seen(
        "MESSAGE_DELETE_BULK",
        &json!({
            "ids": ids,
            "guild_id": "1",
            "channel_id": CHANNEL.to_string(),
        }),
    )
}

struct Log {
    recorder: Recorder,
    world: World,
}

impl Log {
    #[expect(
        clippy::expect_used,
        reason = "a free helper sits outside the #[test] items clippy.toml exempts"
    )]
    async fn new(pool: &PgPool) -> Self {
        let world = World::new(pool).await;
        let mut conn = pool.acquire().await.expect("a connection");
        choose(&mut conn, GUILD, Source::Messages, Choice::Channel(LOG))
            .await
            .expect("the log is on");
        Self { recorder: Recorder(world.poster.clone()), world }
    }

    #[expect(
        clippy::expect_used,
        reason = "a free helper sits outside the #[test] items clippy.toml exempts"
    )]
    async fn set(&self, change: impl FnOnce(&mut LoggingSettingsRow)) {
        let by = Editor { user: 7, slot: Slot::Zayden };
        let settings = &self.world.poster.app.settings.logging;
        settings.update(GUILD, by, change).await.expect("the settings are saved");
    }

    /// The title and the text of each entry.
    #[expect(
        clippy::expect_used,
        reason = "a free helper sits outside the #[test] items clippy.toml exempts"
    )]
    async fn told(
        &self,
        batch: impl IntoIterator<Item = Option<Happened>>,
    ) -> Vec<(String, String)> {
        let batch: Vec<_> = batch.into_iter().flatten().collect();
        let items = self.recorder.record(&batch).await.expect("it is recorded");
        items
            .iter()
            .filter_map(|(_, item)| {
                let embed = serde_json::to_value(item.entry.embed()).ok()?;
                let part = |name: &str| Some(embed.get(name)?.as_str()?.to_owned());
                Some((part("title")?, part("description")?))
            })
            .collect()
    }
}

async fn stored(pool: &PgPool) -> sqlx::Result<i64> {
    sqlx::query_scalar!("SELECT count(*) AS \"count!\" FROM logged_messages")
        .fetch_one(pool)
        .await
}

#[test]
fn a_message_says_who_wrote_what_and_where() {
    let extra = json!({
        "channel_id": THREAD.to_string(),
        "attachments": [{
            "id": "1", "filename": "a.png", "size": 1, "url": "", "proxy_url": "",
        }],
        "sticker_items": [{ "id": "1", "name": "Wave", "format_type": 1 }],
    });
    let happened = sent(&with(message(1, MEMBER, "hello"), &extra)).unwrap();
    assert_eq!(happened.guild, HOME);
    assert_eq!(happened.places, [THREAD, CHANNEL, CATEGORY]);
    let What::Sent(written) = happened.what else { panic!("not sent") };
    assert_eq!(written.roles, [ROLE]);
    let said = written.said.unwrap();
    assert_eq!((said.author, said.name.as_str()), (50, "some_one"));
    assert_eq!((said.text.as_str(), said.bot), ("hello", false));
    assert_eq!(said.files, ["a.png", "Wave (sticker)"]);

    for (by, kind) in [(ZAYDEN, 0), (MEMBER, 7)] {
        let own = with(message(1, by, ""), &json!({ "type": kind }));
        let What::Sent(written) = sent(&own).unwrap().what else {
            panic!("not sent")
        };
        assert_eq!(written.said, None, "from Zayden or Discord itself");
    }
    let direct = with(message(1, MEMBER, "hello"), &json!({ "guild_id": null }));
    assert_eq!(sent(&direct), None);
}

#[test]
fn the_buffer_never_holds_more_than_its_limit() {
    let buffer = Buffer::default();
    let one = deleted(1).unwrap();
    let batch = vec![one.clone(); MOST_WAITING - 1];
    buffer.push(one.clone());
    buffer.push(one);
    buffer.put_back(batch);
    assert_eq!(buffer.take().unwrap().len(), MOST_WAITING);
}

#[test]
fn one_reader_takes_what_waits_in_order() {
    let buffer = Buffer::default();
    let texts = ["one", "two", "three"];
    let [one, two, three] =
        texts.map(|text| sent(&message(1, MEMBER, text)).unwrap());
    assert!(buffer.push(one.clone()), "nobody reads yet");
    assert!(!buffer.push(two.clone()));

    let batch = buffer.take().unwrap();
    assert!(!buffer.push(three.clone()), "still read");
    buffer.put_back(batch);
    assert_eq!(buffer.take(), Some(vec![one, two, three.clone()]));

    assert_eq!(buffer.take(), None);
    assert!(buffer.push(three), "the reader stopped");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_deleted_message_is_shown_and_forgotten(pool: PgPool) {
    let log = Log::new(&pool).await;
    assert_eq!(log.told([sent(&message(1, MEMBER, "*hi*\nthere"))]).await, []);
    assert_eq!(stored(&pool).await.unwrap(), 1);

    let text = format!(
        "**Author:** some\\_one <@50> (`50`)\n**Channel:** <#10> (`10`)\n\
         **Sent:** <t:{NEW_YEAR}:f>\n\n\\*hi\\*\nthere"
    );
    let told = log.told([deleted(1)]).await;
    assert_eq!(told, [("Message deleted".to_owned(), text)]);
    assert_eq!(stored(&pool).await.unwrap(), 0);

    let told = log.told([sent(&message(2, MEMBER, "quick")), deleted(2)]).await;
    assert!(told.first().unwrap().1.ends_with("quick"), "in the same batch");
    assert_eq!(stored(&pool).await.unwrap(), 0);

    let told = log.told([deleted(3)]).await;
    let (title, text) = told.first().unwrap();
    assert_eq!(title, "Message deleted");
    assert!(text.contains("for 24 hours"), "{text}");
    assert!(!text.contains("Author"), "{text}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_edit_shows_both_texts_once(pool: PgPool) {
    let log = Log::new(&pool).await;
    let first = message(1, MEMBER, "one");
    log.told([sent(&first)]).await;
    let preview = with(first, &json!({ "embeds": [{ "title": "a link" }] }));
    assert_eq!(log.told([changed(&preview)]).await, []);

    let told = log.told([edited(message(1, MEMBER, "two"))]).await;
    let (title, text) = told.first().unwrap();
    assert_eq!(title, "Message edited");
    let link = format!("https://discord.com/channels/1/10/{}", message_id(1));
    assert!(text.contains(&link), "{text}");
    assert!(text.ends_with("**Before**\none\n\n**After**\ntwo"), "{text}");
    assert_eq!(log.told([edited(message(1, MEMBER, "two"))]).await, []);

    let told = log.told([deleted(1)]).await;
    assert!(told.first().unwrap().1.ends_with("two"));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_unknown_message_is_told_only_when_it_was_just_edited(pool: PgPool) {
    let log = Log::new(&pool).await;
    assert_eq!(log.told([changed(&message(1, MEMBER, "a link"))]).await, []);
    assert_eq!(stored(&pool).await.unwrap(), 0);

    let told = log.told([edited(message(1, MEMBER, "new"))]).await;
    let text = &told.first().unwrap().1;
    assert!(text.ends_with("**Before**\n-# Not known\n\n**After**\nnew"), "{text}");
    assert_eq!(log.told([edited(message(1, MEMBER, "new"))]).await, []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn long_texts_share_the_room(pool: PgPool) {
    let log = Log::new(&pool).await;
    let long = |letter: &str| message(1, MEMBER, &letter.repeat(4_000));
    log.told([sent(&long("a"))]).await;
    let told = log.told([edited(long("b"))]).await;
    let text = &told.first().unwrap().1;
    assert!(text.chars().count() <= 4_096);
    let count = |letter: &str| text.matches(letter).count();
    assert!(count("a") > 1_600 && count("b") > 1_600, "{text}");

    log.told([edited(message(1, MEMBER, "short"))]).await;
    log.told([sent(&long("c"))]).await;
    let told = log.told([edited(message(1, MEMBER, "short"))]).await;
    assert!(told.first().unwrap().1.matches('c').count() > 3_300);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_purge_becomes_as_many_entries_as_it_needs(pool: PgPool) {
    let log = Log::new(&pool).await;
    let text = "word ".repeat(40);
    log.told((1..=60).map(|it| sent(&message(it, MEMBER, &text)))).await;
    log.told([sent(&message(61, ZAYDEN, "a panel"))]).await;

    let told = log.told([deleted_together(1..=63)]).await;
    let (first, rest) = told.split_first().unwrap();
    assert_eq!(first.0, "Messages deleted together");
    assert!(first.1.contains("**Messages:** 62"), "{}", first.1);
    assert!(first.1.contains("**Without a known text:** 2"), "{}", first.1);
    assert_ne!(rest, []);
    let lines: usize =
        told.iter().map(|it| it.1.matches("some\\_one").count()).sum();
    assert_eq!(lines, 60);
    assert!(told.iter().all(|it| it.1.chars().count() <= 4_096));
    assert_eq!(stored(&pool).await.unwrap(), 0);

    log.told([sent(&message(1, ZAYDEN, "a panel"))]).await;
    assert_eq!(log.told([deleted_together(1..=1)]).await, []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn what_is_left_out_is_neither_kept_nor_told(pool: PgPool) {
    let user = MEMBER.cast_signed();
    let ignored: [fn(&mut LoggingSettingsRow, i64); 2] = [
        |row, _| row.ignored_role_ids = vec![ROLE],
        |row, user| row.ignored_user_ids = vec![user],
    ];
    let log = Log::new(&pool).await;
    for ignore in ignored {
        log.set(|row| ignore(row, user)).await;
        log.told([sent(&message(1, MEMBER, "secret"))]).await;
        let keys = log.world.poster.app.keyring.as_deref().unwrap();
        let id = message_id(1).cast_signed();
        let kept = read(&pool, keys, &[id]).await.unwrap();
        assert_eq!(kept.get(&id).unwrap().said, None);
        assert_eq!(log.told([edited(message(1, MEMBER, "new"))]).await, []);
        assert_eq!(log.told([deleted(1)]).await, []);
        log.set(|row| {
            row.ignored_role_ids.clear();
            row.ignored_user_ids.clear();
        })
        .await;
    }

    for place in [CHANNEL, CATEGORY] {
        log.set(|row| row.ignored_channel_ids = vec![place]).await;
        let batch = [sent(&message(1, MEMBER, "secret")), deleted(1)];
        assert_eq!(log.told(batch).await, []);
        assert_eq!(stored(&pool).await.unwrap(), 0);
        log.set(|row| row.ignored_channel_ids.clear()).await;
    }

    log.told([sent(&message(1, MEMBER, "secret"))]).await;
    log.set(|row| row.ignored_channel_ids = vec![CHANNEL]).await;
    assert_eq!(log.told([deleted(1)]).await, []);
    assert_eq!(stored(&pool).await.unwrap(), 0, "the text goes with the message");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn other_bots_are_left_out_if_the_server_wants(pool: PgPool) {
    let log = Log::new(&pool).await;
    let batch = || [sent(&message(1, OTHER_BOT, "beep")), deleted(1)];
    assert_eq!(log.told(batch()).await.len(), 1);
    log.set(|row| row.skip_bots = true).await;
    assert_eq!(log.told(batch()).await, []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_servers_with_this_log_are_recorded(pool: PgPool) {
    let log = Log::new(&pool).await;
    let away = json!({ "guild_id": AWAY.to_string() });
    let elsewhere = with(message(1, MEMBER, "secret"), &away);
    assert_eq!(log.told([sent(&elsewhere)]).await, []);
    assert_eq!(stored(&pool).await.unwrap(), 0);

    let mut conn = pool.acquire().await.unwrap();
    choose(&mut conn, GUILD, Source::All, Choice::Channel(LOG)).await.unwrap();
    choose(&mut conn, GUILD, Source::Messages, Choice::Follow).await.unwrap();
    let batch = [sent(&message(1, MEMBER, "secret")), deleted(1)];
    assert_eq!(log.told(batch).await, [], "the main log never starts it");
    assert_eq!(stored(&pool).await.unwrap(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_better_plan_only_counts_for_new_messages(pool: PgPool) {
    let log = Log::new(&pool).await;
    log.told([sent(&message(1, MEMBER, "free"))]).await;
    let entitlements = &log.world.poster.app.entitlements;
    let scope = EntitlementScope::Guild(1);
    entitlements.grant(scope, Tier::Pro, "test", "1", None).await.unwrap();
    log.told([sent(&message(2, MEMBER, "pro"))]).await;

    let keys = log.world.poster.app.keyring.as_deref().unwrap();
    let ids = [1, 2].map(|it| message_id(it).cast_signed());
    let kept = read(&pool, keys, &ids).await.unwrap();
    for (id, hours) in ids.iter().zip([24, 7 * 24]) {
        let left = kept.get(id).unwrap().expires_at - Timestamp::now();
        let expected = SignedDuration::from_hours(hours);
        let off = expected - left;
        assert!(off.abs() < SignedDuration::from_mins(1), "{off}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_plan_of_the_owner_counts(pool: PgPool) {
    let log = Log::new(&pool).await;
    let entitlements = &log.world.poster.app.entitlements;
    let scope = EntitlementScope::User(OWNER);
    entitlements.grant(scope, Tier::Ultra, "test", "1", None).await.unwrap();
    GuildOwner::record(&pool, GUILD, OWNER.cast_signed()).await.unwrap();
    log.told([sent(&message(1, MEMBER, "hello"))]).await;

    let keys = log.world.poster.app.keyring.as_deref().unwrap();
    let id = message_id(1).cast_signed();
    let kept = read(&pool, keys, &[id]).await.unwrap();
    let left = kept.get(&id).unwrap().expires_at - Timestamp::now();
    assert!(left.as_hours() >= 29 * 24, "{left}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_text_goes_with_its_message_even_without_keys(pool: PgPool) {
    let mut log = Log::new(&pool).await;
    log.told([sent(&message(1, MEMBER, "secret"))]).await;

    let mut keyless = World::new(&pool).await.poster;
    Arc::get_mut(&mut keyless.app).unwrap().keyring = None;
    log.recorder = Recorder(keyless);
    let told = log.told([deleted(1)]).await;
    assert!(told.first().unwrap().1.contains("isn't known"));
    assert_eq!(stored(&pool).await.unwrap(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_text_never_waits_in_the_database(pool: PgPool) {
    let log = Log::new(&pool).await;
    log.world.discord().refuses.insert(LOG, 500);
    let batch = [sent(&message(1, MEMBER, "secret")), deleted(1)];
    for happened in batch.into_iter().flatten() {
        log.world.poster.memory.messages.push(happened);
    }
    assert_eq!(log.recorder.step(0).await, Some(0));

    let poster = &log.world.poster;
    assert_eq!(poster.step(HOME, 0).await, Some(1), "it has to wait");
    let waiting = sqlx::query_scalar!("SELECT count(*) FROM scheduled_tasks");
    assert_eq!(waiting.fetch_one(&pool).await.unwrap(), Some(0));

    log.world.posted();
    log.world.discord().refuses.clear();
    assert_eq!(poster.step(HOME, 1).await, Some(0));
    let text = log.world.last_text().unwrap();
    assert!(text.ends_with("secret"), "{text}");
    let titles = vec!["Message deleted".to_owned()];
    assert_eq!(log.world.posted(), [(LOG, titles)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn our_other_bots_are_never_shown(pool: PgPool) {
    let log = Log::new(&pool).await;
    log.set(|row| row.skip_bots = false).await;
    let hers = |number| sent(&message(number, MARIA, "from Maria"));
    let theirs = sent(&message(4, MEMBER, "from a member"));
    log.told([hers(1), hers(2), hers(3), theirs]).await;

    let edit = edited(message(1, MARIA, "changed"));
    let told = log.told([edit, deleted(2), deleted_together(1..=4)]).await;
    let [(_, text)] = told.as_slice() else { panic!("{told:?}") };
    assert!(text.contains("from a member"), "{text}");
    assert!(!text.contains("Maria"), "{text}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_deleted_log_channel_stops_the_log(pool: PgPool) {
    let log = Log::new(&pool).await;
    log.world.discord().refuses.insert(LOG, 404);
    log.told([sent(&message(1, MEMBER, "kept for nobody"))]).await;
    for happened in [sent(&message(2, MEMBER, "hello")), deleted(2)] {
        log.world.poster.memory.messages.push(happened.unwrap());
    }
    log.recorder.step(0).await;
    assert_eq!(log.world.poster.step(HOME, 0).await, Some(0));

    let channels = Channels::load(&pool, GUILD).await.unwrap();
    assert_eq!(channels.choice(Source::Messages), Choice::Off);
    assert_eq!(stored(&pool).await.unwrap(), 0);
}
