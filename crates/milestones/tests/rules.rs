#[path = "common/caps.rs"]
mod caps;
mod common;
#[path = "common/store.rs"]
mod store;

use caps::{app, ledger};
use common::{BY, NONE, OF, add_rule, info, register_apps, roles_of};
use contracts::StatInfo;
use jiff::Timestamp;
use milestones::rules::{self, Added, MAX_RULES, Milestone, NewRule};
use milestones::tasks::{self, SYNC, SyncPayload};
use serde_json::Value;
use sqlx::PgPool;
use store::{score, take_tasks};
use zayden_app::applications::Slot;

const GUILD: i64 = 10;
const USER: i64 = 100;

const STAT: StatInfo = info(OF.stat);

const fn rule(threshold: i64) -> NewRule<'static> {
    NewRule { stat: &STAT, threshold, role_id: 105, sticky: true }
}

async fn sync_all(pool: &PgPool) -> milestones::Result<()> {
    let caps = ledger(&app(pool));
    let payload = SyncPayload::all(GUILD, OF.stat);
    tasks::sync(pool, &caps, OF.slot, &payload).await
}

async fn queued_syncs(pool: &PgPool) -> sqlx::Result<Vec<SyncPayload>> {
    let tasks = take_tasks::<SyncPayload>(pool, SYNC).await?;
    Ok(tasks.into_iter().map(|(payload, _)| payload).collect())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_refuses_a_repeat_and_a_rule_past_the_limit(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let zayden = Slot::Zayden;

    let first = rules::add(&mut conn, GUILD, zayden, &rule(1), BY).await.unwrap();
    assert!(matches!(first, Added::Saved(_)), "{first:?}");
    let again = rules::add(&mut conn, GUILD, zayden, &rule(1), BY).await.unwrap();
    assert_eq!(again, Added::Exists);

    for threshold in 2..=MAX_RULES {
        let added = rules::add(&mut conn, GUILD, zayden, &rule(threshold), BY).await;
        assert!(matches!(added, Ok(Added::Saved(_))), "rule {threshold}: {added:?}");
    }
    let past = rules::add(&mut conn, GUILD, zayden, &rule(MAX_RULES + 1), BY).await;
    assert_eq!(past.unwrap(), Added::Full);

    let maria =
        rules::add(&mut conn, GUILD, Slot::Maria, &rule(1), BY).await.unwrap();
    assert!(matches!(maria, Added::Saved(_)), "{maria:?}");

    let saved = rules::list(&pool, GUILD, zayden).await.unwrap();
    assert_eq!(i64::try_from(saved.len()).unwrap(), MAX_RULES);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_queues_a_sync_from_the_start(pool: PgPool) {
    register_apps(&pool).await.unwrap();

    add_rule(&pool, OF, 5, 105, true).await.unwrap();

    let queued = take_tasks::<SyncPayload>(&pool, SYNC).await.unwrap();
    assert_eq!(queued.len(), 1);
    let (payload, run_at) = &queued[0];
    assert_eq!(payload, &SyncPayload {
        guild: GUILD,
        stat: OF.stat.to_owned(),
        after: 0,
        attempt: 0
    });
    assert!(*run_at <= Timestamp::now().as_microsecond(), "due at once");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn remove_ends_the_rule_and_only_for_its_own_guild_and_slot(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let gone = add_rule(&pool, OF, 5, 105, true).await.unwrap();
    let kept = add_rule(&pool, OF, 10, 110, true).await.unwrap();
    score(&pool, OF, USER, 12).await.unwrap();
    sync_all(&pool).await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [105, 110]);
    take_tasks::<Value>(&pool, SYNC).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();

    for (guild, slot) in [(GUILD + 1, Slot::Zayden), (GUILD, Slot::Maria)] {
        let removed =
            rules::remove(&mut conn, guild, slot, gone, &[STAT], BY).await.unwrap();
        assert!(!removed, "guild {guild}, {slot:?}");
    }
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [105, 110]);
    assert_eq!(queued_syncs(&pool).await.unwrap(), []);

    let zayden = Slot::Zayden;
    assert!(
        rules::remove(&mut conn, GUILD, zayden, gone, &[STAT], BY).await.unwrap()
    );

    let left = rules::list(&pool, GUILD, Slot::Zayden).await.unwrap();
    assert_eq!(left.iter().map(|rule| rule.id).collect::<Vec<_>>(), [kept]);
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [110]);
    assert_eq!(queued_syncs(&pool).await.unwrap(), [SyncPayload::all(
        GUILD, OF.stat
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn remove_at_takes_one_role_or_the_whole_milestone(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    for (threshold, role) in [(5, 1), (5, 2), (5, 3), (10, 4)] {
        add_rule(&pool, OF, threshold, role, true).await.unwrap();
    }
    score(&pool, OF, USER, 12).await.unwrap();
    sync_all(&pool).await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [1, 2, 3, 4]);
    take_tasks::<Value>(&pool, SYNC).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let zayden = Slot::Zayden;

    for (guild, slot, stat, threshold, role) in [
        (GUILD, zayden, OF.stat, 7, None),
        (GUILD, zayden, OF.stat, 10, Some(1)),
        (GUILD + 1, zayden, OF.stat, 5, None),
        (GUILD, Slot::Maria, OF.stat, 5, None),
        (GUILD, zayden, "arcade.pie", 5, None),
    ] {
        let at = Milestone { stat, threshold, role };
        let removed =
            rules::remove_at(&mut conn, guild, slot, at, &[STAT], BY).await.unwrap();
        assert_eq!(removed, 0, "{guild} {slot:?} {stat} {threshold} {role:?}");
    }
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [1, 2, 3, 4]);
    assert_eq!(queued_syncs(&pool).await.unwrap(), []);

    let at = Milestone { stat: OF.stat, threshold: 5, role: Some(2) };
    let one =
        rules::remove_at(&mut conn, GUILD, zayden, at, &[STAT], BY).await.unwrap();
    assert_eq!(one, 1);
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [1, 3, 4]);
    assert_eq!(queued_syncs(&pool).await.unwrap().len(), 1);

    let at = Milestone { role: None, ..at };
    let rest =
        rules::remove_at(&mut conn, GUILD, zayden, at, &[STAT], BY).await.unwrap();
    assert_eq!(rest, 2);
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [4]);
    assert_eq!(queued_syncs(&pool).await.unwrap().len(), 1);

    let left = rules::list(&pool, GUILD, zayden).await.unwrap();
    assert_eq!(left.iter().map(|rule| rule.role_id).collect::<Vec<_>>(), [4]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn removing_the_higher_rule_gives_the_lower_role_back(pool: PgPool) {
    let lower_only = USER + 1;
    register_apps(&pool).await.unwrap();
    add_rule(&pool, OF, 5, 105, false).await.unwrap();
    let higher = add_rule(&pool, OF, 10, 110, false).await.unwrap();
    score(&pool, OF, USER, 12).await.unwrap();
    score(&pool, OF, lower_only, 7).await.unwrap();
    sync_all(&pool).await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [110]);
    assert_eq!(roles_of(&pool, OF, lower_only).await.unwrap(), [105]);
    take_tasks::<Value>(&pool, SYNC).await.unwrap();

    let mut conn = pool.acquire().await.unwrap();
    let zayden = Slot::Zayden;
    assert!(
        rules::remove(&mut conn, GUILD, zayden, higher, &[STAT], BY).await.unwrap()
    );
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), NONE);

    let caps = ledger(&app(&pool));
    let queued = queued_syncs(&pool).await.unwrap();
    assert_eq!(queued.len(), 1);
    tasks::sync(&pool, &caps, OF.slot, &queued[0]).await.unwrap();

    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [105]);
    assert_eq!(roles_of(&pool, OF, lower_only).await.unwrap(), [105]);
}
