#[path = "common/caps.rs"]
mod caps;
mod fake;

use std::sync::Arc;

use caps::{Listener, caps};
use contracts::StatChange;
use fake::{ABOVE_BOT, Change, LOW, ME};
use serenity::all::{GuildId, RoleId, UserId};
use sqlx::PgPool;
use verify::{VERIFIED, VerifyError, grant_verified};
use zayden_core::error::Respond;
use zayden_core::{Give, Granted, RoleError, RoleRefusal, as_i64};

const USER: UserId = UserId::new(1);
const ROLE: RoleId = RoleId::new(LOW);

/// Every grant as `(guild, user, role, slot, source, rule)`.
async fn grants(
    pool: &PgPool,
) -> sqlx::Result<Vec<(i64, i64, i64, String, String, String)>> {
    let rows = sqlx::query!(
        "SELECT guild_id, user_id, role_id, slot, source, rule FROM role_grants"
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (row.guild_id, row.user_id, row.role_id, row.slot, row.source, row.rule)
        })
        .collect())
}

fn verified(guild: u64) -> (i64, i64, i64, String, String, String) {
    (
        as_i64(guild),
        as_i64(USER.get()),
        as_i64(LOW),
        "zayden".to_owned(),
        "verify".to_owned(),
        "verified".to_owned(),
    )
}

/// What the stat listeners hear once.
fn change(guild: u64) -> StatChange {
    StatChange {
        slot: ME.slot,
        guild: GuildId::new(guild),
        user: USER,
        stat: VERIFIED.key.to_owned(),
        value: 1,
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_role_is_given_and_recorded(pool: PgPool) {
    let guild = 201;
    let discord = fake::setup(&pool, guild).await;
    let listener = Arc::new(Listener::default());
    discord.member(USER.get(), &[]);

    let granted = grant_verified(
        &discord.http,
        &pool,
        &caps(&pool, &listener),
        ME,
        GuildId::new(guild),
        Give { user: USER, role: ROLE, held: None, reason: None },
    )
    .await
    .unwrap();

    assert_eq!(granted, Granted::Placed);
    assert_eq!(discord.changes(), [Change::Add(USER.get(), LOW)]);
    assert_eq!(grants(&pool).await.unwrap(), [verified(guild)]);
    assert_eq!(*listener.heard.lock().unwrap(), [change(guild)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_member_who_holds_the_role_is_only_recorded(pool: PgPool) {
    let guild = 202;
    let discord = fake::setup(&pool, guild).await;
    let listener = Arc::new(Listener::default());

    let granted = grant_verified(
        &discord.http,
        &pool,
        &caps(&pool, &listener),
        ME,
        GuildId::new(guild),
        Give { user: USER, role: ROLE, held: Some(&[ROLE]), reason: None },
    )
    .await
    .unwrap();

    assert_eq!(granted, Granted::AlreadyHeld);
    assert_eq!(discord.changes(), []);
    assert_eq!(grants(&pool).await.unwrap(), [verified(guild)]);
    assert_eq!(*listener.heard.lock().unwrap(), [change(guild)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_change_already_under_way_is_queued(pool: PgPool) {
    let guild = 203;
    let discord = fake::setup(&pool, guild).await;
    let listener = Arc::new(Listener::default());
    sqlx::query!(
        "INSERT INTO role_placements (guild_id, user_id, role_id, slot, state)
        VALUES ($1, $2, $3, 'zayden', 'adding')",
        as_i64(guild),
        as_i64(USER.get()),
        as_i64(LOW)
    )
    .execute(&pool)
    .await
    .unwrap();

    let granted = grant_verified(
        &discord.http,
        &pool,
        &caps(&pool, &listener),
        ME,
        GuildId::new(guild),
        Give { user: USER, role: ROLE, held: Some(&[]), reason: None },
    )
    .await
    .unwrap();

    assert_eq!(granted, Granted::Queued);
    assert_eq!(discord.changes(), []);
    assert_eq!(*listener.heard.lock().unwrap(), [change(guild)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_refused_role_is_not_recorded(pool: PgPool) {
    let guild = 204;
    let discord = fake::setup(&pool, guild).await;
    let listener = Arc::new(Listener::default());

    let refused = grant_verified(
        &discord.http,
        &pool,
        &caps(&pool, &listener),
        ME,
        GuildId::new(guild),
        Give {
            user: USER,
            role: RoleId::new(ABOVE_BOT),
            held: Some(&[]),
            reason: None,
        },
    )
    .await;

    assert!(matches!(refused, Err(RoleError::Refused(RoleRefusal::AboveBot))));
    assert_eq!(discord.changes(), []);
    assert_eq!(grants(&pool).await.unwrap(), []);
    assert_eq!(*listener.heard.lock().unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_failing_listener_does_not_undo_the_verification(pool: PgPool) {
    let guild = 205;
    let discord = fake::setup(&pool, guild).await;
    let listener = Arc::new(Listener { fails: true, ..Listener::default() });

    let granted = grant_verified(
        &discord.http,
        &pool,
        &caps(&pool, &listener),
        ME,
        GuildId::new(guild),
        Give { user: USER, role: ROLE, held: Some(&[]), reason: None },
    )
    .await
    .unwrap();

    assert_eq!(granted, Granted::Placed);
    assert_eq!(*listener.heard.lock().unwrap(), [change(guild)]);
    assert_eq!(grants(&pool).await.unwrap(), [verified(guild)]);
}

#[test]
fn each_reader_gets_their_own_failure_text() {
    let text = |error: VerifyError| error.user_message().unwrap().into_owned();
    let refused = || RoleError::Refused(RoleRefusal::AboveBot);
    let unreachable = || {
        let down = std::io::Error::from(std::io::ErrorKind::ConnectionReset);
        RoleError::Discord(serenity::Error::Io(down))
    };
    let admin = "I couldn't give them the verification role. Check that I have Manage Roles and that my role is above it.";
    let member =
        "I couldn't give you the verification role. Please tell a server admin.";

    assert_eq!(text(VerifyError::NotVerified(refused())), member);
    assert_eq!(text(VerifyError::NotVerified(unreachable())), member);
    assert_eq!(text(VerifyError::RoleNotGiven(unreachable())), admin);
    assert_eq!(
        text(VerifyError::RoleNotGiven(refused())),
        format!("{admin} {}", RoleRefusal::AboveBot)
    );
}
