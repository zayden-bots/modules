use jiff::{SignedDuration, Timestamp};
use moderation::restrictions::{lifted_entry, restricted_entry};
use moderation::{InfractionKind, NewInfraction};
use serde_json::Value;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::{ApplicationStore, NewApplication, Slot};
use zayden_app::mod_log::{Choice, LOG_TASK, LogPayload, Source, choose};
use zayden_app::parents::ensure_guild;
use zayden_app::restrictions::Action;
use zayden_app::tasks::ScheduledTasks;
use zayden_core::mod_log::Entry;

const APP: i64 = 1001;
const GUILD: i64 = 10;

#[expect(
    clippy::expect_used,
    reason = "a free helper sits outside the #[test] items clippy.toml exempts"
)]
async fn register(pool: &PgPool) {
    ensure_guild(pool, GUILD).await.expect("the guild is stored");
    let app = NewApplication {
        application_id: APP,
        slot: Slot::Zayden,
        bot_user_id: APP,
        name: Slot::Zayden.name(),
        avatar: None,
    };
    ApplicationStore::register_default(pool, &app)
        .await
        .expect("the application registers");
}

async fn pick(pool: &PgPool, source: Source, channel: i64) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    choose(&mut conn, GUILD, source, Choice::Channel(channel)).await
}

/// The channel and the text of every entry that waits, by channel.
async fn queued(pool: &PgPool) -> sqlx::Result<Vec<(i64, String)>> {
    let tasks = ScheduledTasks::claim_due(pool, APP, &[LOG_TASK], 10).await?;
    let mut entries: Vec<_> = tasks
        .iter()
        .filter_map(|task| task.payload::<LogPayload>().ok())
        .filter_map(|entry| {
            let text = entry.message.pointer("/embeds/0/description")?;
            Some((entry.channel, text.as_str()?.to_owned()))
        })
        .collect();
    entries.sort_unstable();
    Ok(entries)
}

const fn infraction(kind: InfractionKind) -> NewInfraction<'static> {
    NewInfraction {
        guild_id: GuildId::new(GUILD.cast_unsigned()),
        target_id: UserId::new(7),
        target_username: "some_name_",
        kind,
        moderator_id: UserId::new(8),
        moderator_username: "moderator",
        points: 3,
        reason: "*stop* [here](https://example.com)",
        slot: Slot::Zayden,
        source: Source::Infractions,
        lasts: None,
        note: None,
    }
}

async fn stored(pool: &PgPool) -> sqlx::Result<i64> {
    sqlx::query_scalar!(r#"SELECT count(*) AS "stored!" FROM infractions"#)
        .fetch_one(pool)
        .await
}

fn text(entry: &Entry) -> Option<(String, String)> {
    let post = serde_json::to_value(entry.post().to_message()).ok()?;
    let part = |name| {
        post.pointer("/embeds/0")?
            .get(name)
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    };
    Some((part("title")?, part("description")?))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_infraction_is_logged_once(pool: PgPool) {
    register(&pool).await;
    pick(&pool, Source::All, 70).await.unwrap();

    infraction(InfractionKind::Warn).record(&pool).await.unwrap();

    let entries = queued(&pool).await.unwrap();
    let [(channel, text)] = entries.as_slice() else {
        panic!("{entries:?}");
    };
    assert_eq!(*channel, 70);
    assert!(text.contains("some\\_name\\_ <@7> (`7`)"), "{text}");
    assert!(text.contains("**Moderator:** <@8> (`8`)"), "{text}");
    assert!(text.contains("**Points:** 3"), "{text}");
    assert!(text.contains("\\*stop\\* \\[here\\]"), "{text}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn without_a_log_channel_the_infraction_is_still_stored(pool: PgPool) {
    register(&pool).await;

    infraction(InfractionKind::Warn).record(&pool).await.unwrap();

    assert_eq!(stored(&pool).await.unwrap(), 1);
    assert_eq!(queued(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_honeypot_infraction_goes_to_the_honeypot_log(pool: PgPool) {
    register(&pool).await;
    pick(&pool, Source::All, 70).await.unwrap();
    pick(&pool, Source::Honeypot, 71).await.unwrap();

    let hit = NewInfraction {
        source: Source::Honeypot,
        note: Some("Unbanned right away."),
        ..infraction(InfractionKind::SoftBan)
    };
    hit.record(&pool).await.unwrap();

    let entries = queued(&pool).await.unwrap();
    let [(channel, text)] = entries.as_slice() else {
        panic!("{entries:?}");
    };
    assert_eq!(*channel, 71);
    assert!(text.contains("**Note:** Unbanned right away."), "{text}");
}

#[test]
fn only_a_mute_entry_says_how_long_it_lasts() {
    let mute = NewInfraction {
        lasts: Some(SignedDuration::from_hours(8)),
        ..infraction(InfractionKind::Mute)
    };

    let (title, muted) = text(&mute.entry()).unwrap();
    assert_eq!(title, "Member muted");
    assert!(muted.contains("**Lasts:** 8 hours"), "{muted}");

    let (title, warned) = text(&infraction(InfractionKind::Warn).entry()).unwrap();
    assert_eq!(title, "Member warned");
    assert!(!warned.contains("**Lasts:**"), "{warned}");
}

#[test]
fn a_restriction_entry_escapes_the_reason() {
    let until = Timestamp::from_second(60).unwrap();
    let entry = restricted_entry(
        (7, "some_name_"),
        8,
        Action::Xp,
        Some(until),
        Some("**spam** <#1>"),
    );

    let (title, text) = text(&entry).unwrap();

    assert_eq!(title, "Member restricted");
    assert!(text.contains("**Member:** some\\_name\\_ <@7> (`7`)"), "{text}");
    assert!(text.contains("**Moderator:** <@8> (`8`)"), "{text}");
    assert!(text.contains("**From:** Earning XP"), "{text}");
    assert!(text.contains("**Lasts:** until <t:60:f>"), "{text}");
    assert!(text.ends_with("\n\n\\*\\*spam\\*\\* <\\#1\\>"), "{text}");
}

#[test]
fn a_lifted_restriction_entry_says_who_got_what_back() {
    let entry = lifted_entry((7, "some_name_"), 8, Action::Trade);

    let (title, text) = text(&entry).unwrap();

    assert_eq!(title, "Restriction lifted");
    assert_eq!(
        text,
        "**Member:** some\\_name\\_ <@7> (`7`)\n**Moderator:** <@8> (`8`)\n**From:** Marketplace"
    );
}
