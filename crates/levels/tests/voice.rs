mod common;

use std::sync::Arc;

use async_trait::async_trait;
use common::app;
use contracts::{ActivityCx, ContractError, StatChange, StatListener};
use jiff::{SignedDuration, Timestamp};
use levels::{LevelsModule, XpRow, voice};
use serenity::all::{ApplicationId, GuildId, Http, TokenError, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::{AppKind, Slot};
use zayden_app::presence::{Seat, VoiceMinutes};
use zayden_app::state::AppState;
use zayden_core::{Capabilities, CapabilityBuilder, Identity, Module};

const GUILD: i64 = 1_001;
const OTHER_GUILD: i64 = 1_002;
const ME: Identity = Identity {
    application_id: ApplicationId::new(500),
    user_id: UserId::new(500),
    slot: Slot::Zayden,
    kind: AppKind::Default,
};
const TICK: SignedDuration = SignedDuration::from_mins(10);

/// Loses the connection, so the caller's transaction can't go on.
struct Disconnecting;

#[async_trait]
impl StatListener for Disconnecting {
    async fn watches(&self, _slot: Slot, _guild: GuildId, _stat: &str) -> bool {
        true
    }

    async fn on_stat(
        &self,
        conn: &mut PgConnection,
        _ev: &StatChange,
    ) -> Result<(), ContractError> {
        sqlx::query_scalar!("SELECT pg_terminate_backend(pg_backend_pid())")
            .fetch_one(conn)
            .await?;
        Ok(())
    }
}

fn caps(app: &Arc<AppState>, listener: Option<Disconnecting>) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    LevelsModule::new().provide(&mut builder);
    if let Some(listener) = listener {
        builder.offer::<dyn StatListener>("disconnecting", Arc::new(listener));
    }
    builder.build(Arc::clone(app))
}

/// Users 1 and 2 talk in `guild` from `since`.
fn talk(app: &AppState, guild: i64, since: Timestamp) {
    let seat = Seat { channel: 5, deafened: false, bot: false };
    for user in [1, 2] {
        app.presence.update(guild, user, Some(seat), since);
    }
}

async fn collect(
    app: &AppState,
    caps: &Capabilities,
    now: Timestamp,
) -> Result<(), TokenError> {
    let http = Http::new("MTAw.test.token".parse()?);
    let cx = ActivityCx { http: &http, app, caps };
    voice::collect(&cx, ME, now).await;
    Ok(())
}

/// All-time minutes by guild and user.
async fn ledger(pool: &PgPool) -> sqlx::Result<Vec<(i64, i64, i64)>> {
    let rows = sqlx::query!(
        "SELECT guild_id, user_id, value FROM stat_values
        WHERE stat = 'levels.voice' AND slot = 'zayden' AND period = 'all'
        ORDER BY guild_id, user_id"
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.guild_id, row.user_id, row.value)).collect())
}

const fn ten(user: i64) -> VoiceMinutes {
    VoiceMinutes { guild: GUILD, user, minutes: 10 }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn minutes_reach_the_ledger_and_pay_xp(pool: PgPool) {
    let app = app(&pool);
    let caps = caps(&app, None);
    let since = Timestamp::now();
    talk(&app, GUILD, since);

    collect(&app, &caps, since + TICK).await.unwrap();
    collect(&app, &caps, since + TICK).await.unwrap();

    assert_eq!(ledger(&pool).await.unwrap(), [(GUILD, 1, 10), (GUILD, 2, 10)]);
    let mut paid = Vec::new();
    for user in [1, 2] {
        let guild = GuildId::new(GUILD.cast_unsigned());
        let row = XpRow::guild_get(&pool, Slot::Zayden, guild, UserId::new(user))
            .await
            .unwrap()
            .unwrap();
        paid.push(row.total_xp);
    }
    assert_eq!(paid, [20, 19], "10 minutes at 2 XP, then a smaller share");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn minutes_are_dropped_where_levels_is_off(pool: PgPool) {
    let app = app(&pool);
    let caps = caps(&app, None);
    app.modules.set(OTHER_GUILD, Slot::Zayden, "levels", false).await.unwrap();
    let since = Timestamp::now();
    talk(&app, GUILD, since);
    talk(&app, OTHER_GUILD, since);

    collect(&app, &caps, since + TICK).await.unwrap();

    assert_eq!(ledger(&pool).await.unwrap(), [(GUILD, 1, 10), (GUILD, 2, 10)]);
    assert_eq!(app.presence.take_minutes(since + TICK), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn minutes_are_left_to_the_bot_that_serves_the_server(pool: PgPool) {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
         VALUES (501, 'zayden', 'default', 501, 'other')"
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!("INSERT INTO guilds (id) VALUES ($1)", GUILD)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query!(
        "INSERT INTO guild_presence (guild_id, application_id) VALUES ($1, 501)",
        GUILD
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = app(&pool);
    let since = Timestamp::now();
    talk(&app, GUILD, since);
    talk(&app, OTHER_GUILD, since);

    collect(&app, &caps(&app, None), since + TICK).await.unwrap();

    let served = [(OTHER_GUILD, 1, 10), (OTHER_GUILD, 2, 10)];
    assert_eq!(ledger(&pool).await.unwrap(), served);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn minutes_wait_while_the_switches_are_unreadable(pool: PgPool) {
    let app = app(&pool);
    let caps = caps(&app, None);
    let since = Timestamp::now();
    talk(&app, GUILD, since);
    pool.close().await;

    collect(&app, &caps, since + TICK).await.unwrap();

    assert_eq!(app.presence.take_minutes(since + TICK), [ten(1), ten(2)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_failed_save_leaves_nothing_and_is_retried(pool: PgPool) {
    let app = app(&pool);
    let since = Timestamp::now();
    talk(&app, GUILD, since);

    let broken = caps(&app, Some(Disconnecting));
    let guild = GuildId::new(GUILD.cast_unsigned());
    let saved =
        voice::record(&pool, &broken, Slot::Zayden, guild, &[ten(1), ten(2)]).await;
    assert!(saved.is_err());
    collect(&app, &broken, since + TICK).await.unwrap();
    assert_eq!(ledger(&pool).await.unwrap(), []);

    collect(&app, &caps(&app, None), since + TICK).await.unwrap();
    assert_eq!(ledger(&pool).await.unwrap(), [(GUILD, 1, 10), (GUILD, 2, 10)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn very_long_talks_saturate_the_activity_only(pool: PgPool) {
    let app = app(&pool);
    let minutes = 100_000;
    app.presence.put_back(&[VoiceMinutes { guild: GUILD, user: 1, minutes }]);

    collect(&app, &caps(&app, None), Timestamp::now()).await.unwrap();

    assert_eq!(ledger(&pool).await.unwrap(), [(GUILD, 1, minutes)]);
    let units = sqlx::query_scalar!("SELECT n FROM reward_counters")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(units, [i32::from(u16::MAX)]);
}
