use std::sync::{Arc, Mutex, PoisonError};

use jiff::{SignedDuration, Timestamp};
use moderation::lifted::{
    HONEYPOT_REASON,
    LiftedBans,
    has_recent_points,
    lift_ban,
    lifted_ban,
};
use moderation::{
    BAN_POINTS,
    InfractionKind,
    ModerationError,
    NewInfraction,
    RecentPoints,
    next_step,
    recent_points,
};
use serde_json::{Value, json};
use serenity::all::audit_log::AuditLogEntry;
use serenity::all::{GuildId, Http, HttpBuilder, Permissions, Token, UserId};
use sqlx::PgPool;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use zayden_app::applications::Slot;
use zayden_app::config::{ModerationSettingsRow, SettingsStore};
use zayden_app::mod_log::Source;

const HOME: GuildId = GuildId::new(1_001);
const AWAY: GuildId = GuildId::new(1_002);
const TARGET: UserId = UserId::new(7);
const ZAYDEN: UserId = UserId::new(50);

const MODERATOR: Option<Permissions> = Some(Permissions::MODERATE_MEMBERS);
const MAY_BAN: Option<Permissions> = Some(Permissions::BAN_MEMBERS);

fn hours_ago(hours: i64) -> Timestamp {
    Timestamp::now() - SignedDuration::from_hours(hours)
}

/// An infraction from `hours` ago.
async fn infraction(
    pool: &PgPool,
    guild_id: GuildId,
    points: i32,
    hours: i32,
) -> sqlx::Result<()> {
    NewInfraction {
        guild_id,
        target_id: TARGET,
        target_username: "target",
        kind: InfractionKind::Warn,
        moderator_id: UserId::new(8),
        moderator_username: "moderator",
        points,
        reason: "reason",
        slot: Slot::Zayden,
        source: Source::Infractions,
        lasts: None,
        note: None,
    }
    .record(pool)
    .await?;
    sqlx::query!(
        "UPDATE infractions SET created_at = now() - make_interval(hours => $1)
         WHERE id = (SELECT MAX(id) FROM infractions)",
        hours
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn points(pool: &PgPool, guild_id: GuildId) -> sqlx::Result<(i64, i64)> {
    let RecentPoints { kept, given } = recent_points(pool, guild_id, TARGET).await?;
    Ok((kept, given))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn kept_points_drop_by_one_a_day(pool: PgPool) {
    infraction(&pool, HOME, 5, 24 * 30).await.unwrap();
    assert_eq!(points(&pool, HOME).await.unwrap(), (0, 5));

    // The penalty for one more point: 5 is a ban, 4 to 2 are mutes, 1 is a warning.
    let days = [(5, 5), (4, 5), (3, 4), (2, 3), (1, 2), (0, 1), (0, 1)];
    for (day, (kept, penalty)) in (0..).zip(days) {
        let lifted_at = hours_ago(day * 24 + 1);
        lift_ban(&pool, HOME, TARGET, lifted_at, false).await.unwrap();

        let recent = recent_points(&pool, HOME, TARGET).await.unwrap();
        assert_eq!(recent, RecentPoints { kept, given: 0 }, "day {day}");
        assert_eq!(next_step(recent, 1, MAY_BAN).unwrap(), penalty, "day {day}");

        sqlx::query!("DELETE FROM lifted_bans").execute(&pool).await.unwrap();
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_reset_clears_the_points_at_once(pool: PgPool) {
    infraction(&pool, HOME, 5, 48).await.unwrap();
    infraction(&pool, AWAY, 3, 48).await.unwrap();

    lift_ban(&pool, HOME, TARGET, hours_ago(24), true).await.unwrap();
    assert_eq!(points(&pool, HOME).await.unwrap(), (0, 0));
    assert_eq!(points(&pool, AWAY).await.unwrap(), (0, 3), "another server");

    infraction(&pool, HOME, 2, 1).await.unwrap();
    assert_eq!(points(&pool, HOME).await.unwrap(), (0, 2));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_new_infraction_stops_the_decay(pool: PgPool) {
    infraction(&pool, HOME, 5, 24 * 30).await.unwrap();
    lift_ban(&pool, HOME, TARGET, hours_ago(24 * 10), false).await.unwrap();
    assert_eq!(points(&pool, HOME).await.unwrap(), (0, 0));

    infraction(&pool, HOME, 1, 24 * 8 - 1).await.unwrap();
    assert_eq!(points(&pool, HOME).await.unwrap(), (3, 1));

    infraction(&pool, HOME, 1, 24).await.unwrap();
    assert_eq!(points(&pool, HOME).await.unwrap(), (3, 2), "a later one");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_infraction_without_points_stops_the_decay_too(pool: PgPool) {
    infraction(&pool, HOME, 5, 24 * 30).await.unwrap();
    lift_ban(&pool, HOME, TARGET, hours_ago(24 * 10), false).await.unwrap();
    infraction(&pool, HOME, 0, 24 * 9 - 1).await.unwrap();

    assert_eq!(points(&pool, HOME).await.unwrap(), (4, 0));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn no_more_than_a_ban_is_kept(pool: PgPool) {
    infraction(&pool, HOME, i32::MAX, 48).await.unwrap();
    infraction(&pool, HOME, i32::MAX, 48).await.unwrap();
    lift_ban(&pool, HOME, TARGET, hours_ago(1), false).await.unwrap();

    assert_eq!(points(&pool, HOME).await.unwrap(), (BAN_POINTS, 0));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_second_lifted_ban_starts_from_what_was_left(pool: PgPool) {
    infraction(&pool, HOME, 5, 24 * 30).await.unwrap();
    lift_ban(&pool, HOME, TARGET, hours_ago(24 * 20), true).await.unwrap();
    infraction(&pool, HOME, 2, 24 * 10).await.unwrap();
    lift_ban(&pool, HOME, TARGET, hours_ago(1), false).await.unwrap();

    assert_eq!(points(&pool, HOME).await.unwrap(), (2, 0));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn reading_the_audit_log_again_changes_nothing(pool: PgPool) {
    infraction(&pool, HOME, 5, 24 * 30).await.unwrap();
    infraction(&pool, HOME, 0, 24 * 11 - 1).await.unwrap();

    for _ in 0..2 {
        for lifted_at in [hours_ago(24 * 12), hours_ago(24 * 2 + 1)] {
            lift_ban(&pool, HOME, TARGET, lifted_at, false).await.unwrap();
        }
        assert_eq!(points(&pool, HOME).await.unwrap(), (2, 0));
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn kept_points_end_after_six_months(pool: PgPool) {
    infraction(&pool, HOME, 5, 24 * 220).await.unwrap();
    lift_ban(&pool, HOME, TARGET, hours_ago(24 * 200), false).await.unwrap();
    infraction(&pool, HOME, 1, 24 * 200 - 1).await.unwrap();
    infraction(&pool, HOME, 1, 24).await.unwrap();

    assert_eq!(points(&pool, HOME).await.unwrap(), (0, 1));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_member_without_infractions_is_not_stored(pool: PgPool) {
    infraction(&pool, AWAY, 1, 24).await.unwrap();
    lift_ban(&pool, HOME, TARGET, hours_ago(1), false).await.unwrap();

    let rows =
        sqlx::query_scalar!(r#"SELECT COUNT(*) AS "count!" FROM lifted_bans"#)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(rows, 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_servers_with_recent_points_read_the_audit_log(pool: PgPool) {
    infraction(&pool, HOME, 1, 24 * 220).await.unwrap();
    infraction(&pool, HOME, 0, 24).await.unwrap();
    infraction(&pool, AWAY, 1, 24).await.unwrap();

    assert!(!has_recent_points(&pool, HOME).await.unwrap());
    assert!(has_recent_points(&pool, AWAY).await.unwrap());
}

const BAN: u8 = 22;
const UNBAN: u8 = 23;
const STAFF: UserId = UserId::new(8);

fn entry(id: u64, action: u8, by: UserId, reason: Option<&str>) -> Value {
    json!({
        "id": id.to_string(),
        "action_type": action,
        "user_id": by.get().to_string(),
        "target_id": TARGET.get().to_string(),
        "reason": reason,
    })
}

fn target(entry: Value) -> serde_json::Result<Option<UserId>> {
    Ok(lifted_ban(&serde_json::from_value::<AuditLogEntry>(entry)?, ZAYDEN))
}

/// The id Discord gives something that happened `hours` ago.
fn snowflake(hours: i64) -> u64 {
    const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;
    (hours_ago(hours).as_millisecond() - DISCORD_EPOCH_MS).cast_unsigned() << 22
}

type Requests = Arc<Mutex<Vec<String>>>;

async fn serve(
    mut socket: TcpStream,
    status: u16,
    body: String,
    requests: Requests,
) -> Option<()> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 4096];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = socket.read(&mut chunk).await.ok().filter(|read| *read > 0)?;
        head.extend_from_slice(chunk.get(..read)?);
    }
    let head = String::from_utf8_lossy(&head);
    let path = head.split_whitespace().nth(1)?.strip_prefix("/api/v10/")?;
    requests.lock().unwrap_or_else(PoisonError::into_inner).push(path.to_owned());
    let response = format!(
        "HTTP/1.1 {status} Fake\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await.ok()?;
    socket.shutdown().await.ok()
}

#[expect(
    clippy::expect_used,
    reason = "a free helper sits outside the #[test] items clippy.toml exempts"
)]
async fn discord(status: u16, body: &Value) -> (Http, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("the port is known");
    let requests = Requests::default();
    let seen = Arc::clone(&requests);
    let body = body.to_string();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(serve(socket, status, body.clone(), Arc::clone(&seen)));
        }
    });
    let token: Token = "MTAw.test.token".parse().expect("a well-formed token");
    let http = HttpBuilder::new(token)
        .proxy(format!("http://{address}"))
        .ratelimiter_disabled(true)
        .build();
    (http, requests)
}

fn audit_log(entries: &[Value]) -> Value {
    json!({
        "audit_log_entries": entries,
        "auto_moderation_rules": [],
        "application_commands": [],
        "guild_scheduled_events": [],
        "integrations": [],
        "threads": [],
        "users": [],
        "webhooks": [],
    })
}

fn settings(pool: &PgPool) -> SettingsStore<ModerationSettingsRow> {
    SettingsStore::new(pool.clone(), broadcast::channel(1).0)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn bans_lifted_while_the_bot_was_away_count(pool: PgPool) {
    infraction(&pool, HOME, 5, 24 * 30).await.unwrap();
    // Newest first, as Discord sends them.
    let (http, requests) = discord(
        200,
        &audit_log(&[
            entry(snowflake(1), UNBAN, ZAYDEN, Some(HONEYPOT_REASON)),
            entry(snowflake(24 * 2 + 1), UNBAN, STAFF, None),
            entry(snowflake(24 * 3 + 2), UNBAN, STAFF, None),
        ]),
    )
    .await;
    let settings = settings(&pool);
    let lifted = LiftedBans { pool: &pool, settings: &settings, me: ZAYDEN };

    lifted.catch_up(&http, HOME).await.unwrap();
    assert_eq!(points(&pool, HOME).await.unwrap(), (2, 0), "3 days in all");

    lifted.catch_up(&http, HOME).await.unwrap();
    assert_eq!(points(&pool, HOME).await.unwrap(), (2, 0), "read again");

    lifted.catch_up(&http, AWAY).await.unwrap();
    let path = format!("guilds/{HOME}/audit-logs?action_type=23&limit=100");
    let requests = requests.lock().unwrap().clone();
    assert_eq!(requests, [path.as_str(), path.as_str()], "none for AWAY");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_server_chooses_a_reset(pool: PgPool) {
    infraction(&pool, HOME, 5, 24 * 30).await.unwrap();
    let settings = settings(&pool);
    settings
        .update_unlogged(1_001, |row| row.reset_lifted_bans = true)
        .await
        .unwrap();
    let lifted = LiftedBans { pool: &pool, settings: &settings, me: ZAYDEN };
    let (http, _) =
        discord(200, &audit_log(&[entry(snowflake(1), UNBAN, STAFF, None)])).await;

    lifted.catch_up(&http, HOME).await.unwrap();

    assert_eq!(points(&pool, HOME).await.unwrap(), (0, 0));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_hidden_audit_log_is_no_error(pool: PgPool) {
    infraction(&pool, HOME, 5, 24).await.unwrap();
    let settings = settings(&pool);
    let lifted = LiftedBans { pool: &pool, settings: &settings, me: ZAYDEN };

    let missing = json!({ "code": 50013, "message": "Missing Permissions" });
    let (hidden, _) = discord(403, &missing).await;
    lifted.catch_up(&hidden, HOME).await.unwrap();
    let (broken, _) = discord(400, &missing).await;
    assert!(lifted.catch_up(&broken, HOME).await.is_err());

    assert_eq!(points(&pool, HOME).await.unwrap(), (0, 5));
}

#[test]
fn only_an_unban_by_staff_lifts_a_ban() {
    let other_zayden = UserId::new(51);

    for reason in [None, Some("appealed")] {
        assert_eq!(target(entry(9, UNBAN, STAFF, reason)).unwrap(), Some(TARGET));
    }
    assert_eq!(target(entry(9, BAN, STAFF, None)).unwrap(), None);
    assert_eq!(target(entry(9, UNBAN, ZAYDEN, None)).unwrap(), None);
    let honeypot = entry(9, UNBAN, other_zayden, Some(HONEYPOT_REASON));
    assert_eq!(target(honeypot).unwrap(), None);
}

#[test]
fn a_ban_needs_the_ban_permission() {
    let recent = RecentPoints { kept: 0, given: BAN_POINTS - 1 };

    assert_eq!(next_step(recent, 0, MODERATOR).unwrap(), BAN_POINTS - 1);
    for refused in [MODERATOR, None] {
        assert!(matches!(
            next_step(recent, 1, refused),
            Err(ModerationError::CannotBan)
        ));
    }
    for held in [Permissions::BAN_MEMBERS, Permissions::ADMINISTRATOR] {
        assert_eq!(next_step(recent, i32::MAX, Some(held)).unwrap(), BAN_POINTS);
    }
}

#[test]
fn kept_points_end_in_the_longest_mute_without_the_ban_permission() {
    let recent = |kept, given| RecentPoints { kept, given };

    assert_eq!(next_step(recent(5, 0), 1, MODERATOR).unwrap(), BAN_POINTS - 1);
    assert_eq!(next_step(recent(5, 3), 1, MODERATOR).unwrap(), BAN_POINTS - 1);
    assert_eq!(next_step(recent(5, 0), 1, MAY_BAN).unwrap(), BAN_POINTS);
    assert_eq!(next_step(recent(2, 0), 1, MODERATOR).unwrap(), 3);

    assert!(matches!(
        next_step(recent(5, 4), 1, MODERATOR),
        Err(ModerationError::CannotBan)
    ));
}
