#[path = "common/apps.rs"]
mod apps;
#[path = "common/defs.rs"]
mod defs;
#[path = "common/queue.rs"]
mod queue;

use apps::{MARIA_APP, ZAYDEN_APP, register_apps};
use contracts::{BoardPeriod, ScopeKind};
use defs::MEMBERS;
use jiff::{SignedDuration, Timestamp};
use leaderboard::LeaderboardModule;
use leaderboard::podium::{self, Added, NewRule};
use leaderboard::posts::{self, NewLive, Payout};
use leaderboard::tasks::{CLOSE, GUILD, GuildPayload, tick};
use queue::take_tasks;
use serde_json::Value;
use serenity::all::{ApplicationId, UserId};
use sqlx::PgPool;
use zayden_app::applications::{AppKind, Slot};
use zayden_app::mod_log::Editor;
use zayden_core::{Identity, Module, Scheduled};

const CUSTOM_APP: i64 = 2_001;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };
/// 2026-12-16 12:00 UTC.
const NOW: Timestamp = Timestamp::constant(1_797_422_400, 0);

const fn identity(application: i64, slot: Slot, kind: AppKind) -> Identity {
    Identity {
        application_id: ApplicationId::new(application.cast_unsigned()),
        user_id: UserId::new(1),
        slot,
        kind,
    }
}

async fn rule(pool: &PgPool, guild: i64, slot: Slot) -> sqlx::Result<()> {
    let rule = NewRule {
        board: &MEMBERS,
        channel_id: None,
        period: BoardPeriod::Week,
        places: 1,
        role_id: Some(500),
        announce_channel_id: None,
    };
    let mut conn = pool.acquire().await?;
    let added = podium::add(&mut conn, guild, slot, &rule, BY).await?;
    assert!(matches!(added, Added::Saved(_)), "{added:?}");
    Ok(())
}

async fn live_board(pool: &PgPool, guild: i64) -> sqlx::Result<()> {
    let post = NewLive {
        board: &MEMBERS,
        scope: ScopeKind::Server,
        scope_channel_id: None,
        period: BoardPeriod::All,
        channel_id: 600,
    };
    let mut conn = pool.acquire().await?;
    let added = posts::add_live(&mut conn, guild, Slot::Zayden, &post, BY).await?;
    assert!(matches!(added, Added::Saved(_)), "{added:?}");
    Ok(())
}

/// Hands the guild's Zayden slot to a custom bot.
async fn custom_bot(pool: &PgPool, guild: i64) -> sqlx::Result<()> {
    sqlx::query!(
        r"INSERT INTO applications
             (application_id, slot, kind, bot_user_id, name, public_key, token_ct,
              token_nonce, key_id, registered_by)
         VALUES ($1, 'zayden', 'custom', $1, 'custom', 'key', '\x00', '\x00', 1, 1)",
        CUSTOM_APP
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO application_guilds (guild_id, slot, application_id, attached_by)
         VALUES ($1, 'zayden', $2, 1)",
        guild,
        CUSTOM_APP
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO guild_presence (guild_id, application_id) VALUES ($1, $2)",
        guild,
        CUSTOM_APP
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO entitlements (provider, external_id, scope_type, scope_id, tier)
         VALUES ('test', 'custom', 'guild', $1, 'ultra')",
        guild
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// `(guild, application)` of every queued guild task.
async fn guild_tasks(pool: &PgPool) -> sqlx::Result<Vec<(i64, i64)>> {
    let tasks = take_tasks::<GuildPayload>(pool, GUILD).await?;
    Ok(tasks
        .into_iter()
        .map(|task| (task.payload.guild, task.application))
        .collect())
}

/// `(key, application)` of every queued close task.
async fn close_tasks(pool: &PgPool) -> sqlx::Result<Vec<(String, i64)>> {
    let tasks = take_tasks::<Value>(pool, CLOSE).await?;
    Ok(tasks.into_iter().map(|task| (task.key, task.application)).collect())
}

fn close_task(application: i64) -> (String, i64) {
    ("leaderboard:close".to_owned(), application)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn tick_queues_one_task_per_served_guild(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    rule(&pool, 1, Slot::Zayden).await.unwrap();
    live_board(&pool, 2).await.unwrap();
    rule(&pool, 3, Slot::Zayden).await.unwrap();
    live_board(&pool, 3).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let payout =
        Payout { key: "fake.weekly", period: BoardPeriod::Week, name: "Draw" };
    posts::set_results(&mut conn, 4, Slot::Zayden, payout, 600, BY).await.unwrap();
    drop(conn);
    rule(&pool, 5, Slot::Zayden).await.unwrap();
    custom_bot(&pool, 5).await.unwrap();
    rule(&pool, 6, Slot::Maria).await.unwrap();
    let serving = sqlx::query_scalar!(
        r#"SELECT serving_application(5, 'zayden') AS "application!""#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(serving, CUSTOM_APP);
    sqlx::query!("DELETE FROM scheduled_tasks").execute(&pool).await.unwrap();

    let zayden = identity(ZAYDEN_APP, Slot::Zayden, AppKind::Default);
    tick(&pool, zayden, NOW).await.unwrap();
    let later = NOW + SignedDuration::from_mins(10);
    tick(&pool, zayden, later).await.unwrap();

    assert_eq!(guild_tasks(&pool).await.unwrap(), [
        (1, ZAYDEN_APP),
        (2, ZAYDEN_APP),
        (3, ZAYDEN_APP),
    ]);
    assert_eq!(close_tasks(&pool).await.unwrap(), [close_task(ZAYDEN_APP)]);

    let custom = identity(CUSTOM_APP, Slot::Zayden, AppKind::Custom);
    tick(&pool, custom, NOW).await.unwrap();
    tick(&pool, custom, later).await.unwrap();

    assert_eq!(guild_tasks(&pool).await.unwrap(), [(5, CUSTOM_APP)]);
    assert_eq!(close_tasks(&pool).await.unwrap(), []);

    let maria = identity(MARIA_APP, Slot::Maria, AppKind::Default);
    tick(&pool, maria, NOW).await.unwrap();

    assert_eq!(guild_tasks(&pool).await.unwrap(), [(6, MARIA_APP)]);
    assert_eq!(close_tasks(&pool).await.unwrap(), [close_task(MARIA_APP)]);
}

#[test]
fn the_tick_runs_a_minute_past_every_tenth() {
    let me = identity(ZAYDEN_APP, Slot::Zayden, AppKind::Default);

    let mut jobs = LeaderboardModule::new().entity_jobs(me);

    assert_eq!(jobs.len(), 1);
    let job = jobs.pop().unwrap().unwrap();
    let mut at = NOW;
    for minutes in [1, 11, 21, 31, 41, 51, 61] {
        at = job.next_run(at).unwrap();
        assert_eq!(at, NOW + SignedDuration::from_mins(minutes));
    }
}
