#[path = "common/ages.rs"]
mod ages;
#[path = "common/caps.rs"]
mod caps;
mod common;
#[path = "common/store.rs"]
mod store;

use ages::{created_days_ago, set_account_age};
use caps::{app, ledger};
use common::{NONE, OF, add_rule, register_apps, roles_of};
use contracts::StatRef;
use jiff::{SignedDuration, Timestamp};
use milestones::tasks::{self, MEMBER, MemberPayload, SYNC, SyncPayload};
use serde_json::Value;
use sqlx::PgPool;
use store::{score, take_tasks};
use zayden_app::applications::Slot;

const GUILD: i64 = 10;
const USER: i64 = 100;

/// Users 1 to 501, each exactly at 10: one more than a page.
async fn seed_more_than_a_page(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO stat_values (stat, slot, guild_id, user_id, period, bucket, value)
         SELECT $1, $2, $3, n, 'all', '-infinity'::date, 10
         FROM generate_series(1, 501) AS n",
        OF.stat,
        OF.slot.as_str(),
        GUILD
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn holders(pool: &PgPool, role: i64) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar!(
        "SELECT user_id FROM role_grants WHERE role_id = $1 ORDER BY user_id",
        role
    )
    .fetch_all(pool)
    .await
}

async fn queued_syncs(pool: &PgPool) -> sqlx::Result<Vec<SyncPayload>> {
    let tasks = take_tasks::<SyncPayload>(pool, SYNC).await?;
    Ok(tasks.into_iter().map(|(payload, _)| payload).collect())
}

fn member_payload(user: i64) -> MemberPayload {
    MemberPayload { guild: GUILD, user, stat: OF.stat.to_owned(), attempt: 0 }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn sync_reaches_members_who_passed_before_the_rule(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    for (user, value) in [(1, 12), (2, 10), (3, 9)] {
        score(&pool, OF, user, value).await.unwrap();
    }
    add_rule(&pool, OF, 10, 110, true).await.unwrap();
    let caps = ledger(&app(&pool));

    tasks::sync(&pool, &caps, OF.slot, &SyncPayload::all(GUILD, OF.stat))
        .await
        .unwrap();

    assert_eq!(holders(&pool, 110).await.unwrap(), [1, 2]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn sync_pages_through_more_than_500_members(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    seed_more_than_a_page(&pool).await.unwrap();
    add_rule(&pool, OF, 10, 110, true).await.unwrap();
    take_tasks::<Value>(&pool, SYNC).await.unwrap();
    let caps = ledger(&app(&pool));
    let start = SyncPayload::all(GUILD, OF.stat);

    tasks::sync(&pool, &caps, OF.slot, &start).await.unwrap();

    assert_eq!(holders(&pool, 110).await.unwrap(), (1..=500).collect::<Vec<i64>>());
    let next = queued_syncs(&pool).await.unwrap();
    assert_eq!(next, [SyncPayload { after: 500, ..start }]);

    tasks::sync(&pool, &caps, OF.slot, &next[0]).await.unwrap();

    assert_eq!(holders(&pool, 110).await.unwrap(), (1..=501).collect::<Vec<i64>>());
    assert_eq!(queued_syncs(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_rule_added_mid_sync_starts_over_beside_the_next_page(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    seed_more_than_a_page(&pool).await.unwrap();
    add_rule(&pool, OF, 10, 110, true).await.unwrap();
    take_tasks::<Value>(&pool, SYNC).await.unwrap();
    let caps = ledger(&app(&pool));
    let start = SyncPayload::all(GUILD, OF.stat);
    tasks::sync(&pool, &caps, OF.slot, &start).await.unwrap();

    add_rule(&pool, OF, 5, 105, true).await.unwrap();

    assert_eq!(queued_syncs(&pool).await.unwrap(), [start.clone(), SyncPayload {
        after: 500,
        ..start
    }]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn nothing_happens_while_the_stats_module_is_off(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    score(&pool, OF, USER, 12).await.unwrap();
    add_rule(&pool, OF, 10, 110, true).await.unwrap();
    take_tasks::<Value>(&pool, SYNC).await.unwrap();
    let app = app(&pool);
    let caps = ledger(&app);
    app.modules.set(GUILD, OF.slot, "party", false).await.unwrap();

    tasks::sync(&pool, &caps, OF.slot, &SyncPayload::all(GUILD, OF.stat))
        .await
        .unwrap();
    tasks::member(&pool, &caps, OF.slot, &member_payload(USER)).await.unwrap();

    assert_eq!(holders(&pool, 110).await.unwrap(), NONE);
    assert_eq!(queued_syncs(&pool).await.unwrap(), []);
    assert_eq!(take_tasks::<Value>(&pool, MEMBER).await.unwrap(), []);

    app.modules.set(GUILD, OF.slot, "party", true).await.unwrap();
    tasks::sync(&pool, &caps, OF.slot, &SyncPayload::all(GUILD, OF.stat))
        .await
        .unwrap();

    assert_eq!(holders(&pool, 110).await.unwrap(), [USER]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn member_gives_the_role_to_an_old_enough_account(pool: PgPool) {
    let bystander = USER + 1;
    register_apps(&pool).await.unwrap();
    score(&pool, OF, USER, 12).await.unwrap();
    score(&pool, OF, bystander, 12).await.unwrap();
    add_rule(&pool, OF, 10, 110, true).await.unwrap();
    let caps = ledger(&app(&pool));

    tasks::member(&pool, &caps, OF.slot, &member_payload(USER)).await.unwrap();

    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [110]);
    assert_eq!(roles_of(&pool, OF, bystander).await.unwrap(), NONE);
    assert_eq!(take_tasks::<Value>(&pool, MEMBER).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_lower_account_age_lets_a_waiting_member_in(pool: PgPool) {
    let waiting = created_days_ago(20).unwrap();
    register_apps(&pool).await.unwrap();
    set_account_age(&pool, GUILD, 30).await.unwrap();
    score(&pool, OF, waiting, 12).await.unwrap();
    add_rule(&pool, OF, 10, 110, true).await.unwrap();
    let caps = ledger(&app(&pool));
    tasks::member(&pool, &caps, OF.slot, &member_payload(waiting)).await.unwrap();

    let queued = take_tasks::<MemberPayload>(&pool, MEMBER).await.unwrap();
    let [(payload, run_at)] = queued.as_slice() else {
        panic!("one look: {queued:?}");
    };
    let tomorrow = Timestamp::now() + SignedDuration::from_hours(24);
    assert!(*run_at <= tomorrow.as_microsecond(), "not 10 days from now");

    set_account_age(&pool, GUILD, 14).await.unwrap();
    tasks::member(&pool, &caps, OF.slot, payload).await.unwrap();

    assert_eq!(roles_of(&pool, OF, waiting).await.unwrap(), [110]);
    assert_eq!(take_tasks::<Value>(&pool, MEMBER).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_resync_covers_every_stat_and_bot_of_one_guild(pool: PgPool) {
    let maria = StatRef { slot: Slot::Maria, ..OF };
    let pie = StatRef { stat: "arcade.pie", ..OF };
    let elsewhere = StatRef { guild: 11.into(), ..OF };
    register_apps(&pool).await.unwrap();
    for (of, role) in [(OF, 1), (OF, 2), (maria, 3), (pie, 4), (elsewhere, 5)] {
        add_rule(&pool, of, role, 100 + role, true).await.unwrap();
    }
    take_tasks::<Value>(&pool, SYNC).await.unwrap();

    let mut conn = pool.acquire().await.unwrap();
    tasks::resync_guild(&mut conn, GUILD).await.unwrap();

    assert_eq!(queued_syncs(&pool).await.unwrap(), [
        SyncPayload::all(GUILD, OF.stat),
        SyncPayload::all(GUILD, pie.stat),
        SyncPayload::all(GUILD, OF.stat),
    ]);
}
