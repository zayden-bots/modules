#[path = "common/ages.rs"]
mod ages;
mod common;
#[path = "common/store.rs"]
mod store;

use std::time::Duration;

use ages::{created_days_ago, set_account_age};
use common::{NONE, OF, add_rule, register_apps, roles_of};
use contracts::StatRef;
use contracts::eligibility::eligible_at;
use jiff::Timestamp;
use milestones::engine::Rules;
use milestones::tasks::{MEMBER, MemberPayload};
use serde_json::Value;
use serenity::all::{GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use store::{score, take_tasks};
use tokio::time::timeout;
use zayden_app::applications::Slot;
use zayden_app::role_grants::ROLE_TASK;
use zayden_app::stats;
use zayden_core::{as_i64, as_u64};

const GUILD: i64 = 10;
const USER: i64 = 100;

async fn give(
    pool: &PgPool,
    of: StatRef<'_>,
    user: i64,
    value: i64,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    if let Some(rules) = Rules::lock(&mut tx, of).await? {
        rules.apply(&mut tx, &[(user, value)], Timestamp::now()).await?;
    }
    tx.commit().await
}

/// What `tasks::member` does for `USER`, leaving the commit to the caller.
async fn decide(conn: &mut PgConnection) -> sqlx::Result<()> {
    if let Some(rules) = Rules::lock(conn, OF).await? {
        let guild = as_i64(OF.guild.get());
        let value = stats::total(conn, OF.slot, guild, OF.stat, USER).await?;
        rules.apply(conn, &[(USER, value)], Timestamp::now()).await?;
    }
    Ok(())
}

async fn all_grants(pool: &PgPool) -> sqlx::Result<Vec<(i64, String, i64)>> {
    let rows = sqlx::query!(
        "SELECT guild_id, slot, role_id FROM role_grants
         ORDER BY guild_id, slot, role_id"
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|r| (r.guild_id, r.slot, r.role_id)).collect())
}

/// Rule, role and `granted_at` in microseconds.
async fn stamped_grants(pool: &PgPool) -> sqlx::Result<Vec<(String, i64, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT rule, role_id,
                  (extract(epoch FROM granted_at) * 1000000)::bigint AS "granted_at!"
           FROM role_grants ORDER BY role_id"#
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|r| (r.rule, r.role_id, r.granted_at)).collect())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn sticky_roles_add_up_to_the_value(pool: PgPool) {
    for (threshold, role) in [(5, 105), (10, 110), (20, 120)] {
        add_rule(&pool, OF, threshold, role, true).await.unwrap();
    }

    give(&pool, OF, USER, 12).await.unwrap();

    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [105, 110]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn replacing_rules_leave_only_the_highest_reached(pool: PgPool) {
    for (threshold, role) in [(5, 105), (10, 110), (20, 120)] {
        add_rule(&pool, OF, threshold, role, false).await.unwrap();
    }

    for (value, role) in [(7, 105), (12, 110), (20, 120)] {
        give(&pool, OF, USER, value).await.unwrap();

        assert_eq!(
            roles_of(&pool, OF, USER).await.unwrap(),
            [role],
            "at value {value}"
        );
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_sticky_rule_above_replaces_a_replacing_one(pool: PgPool) {
    add_rule(&pool, OF, 5, 105, true).await.unwrap();
    add_rule(&pool, OF, 10, 110, false).await.unwrap();
    add_rule(&pool, OF, 20, 120, true).await.unwrap();

    give(&pool, OF, USER, 12).await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [105, 110]);

    give(&pool, OF, USER, 20).await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [105, 120]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn rules_at_one_threshold_give_every_role(pool: PgPool) {
    add_rule(&pool, OF, 5, 105, false).await.unwrap();
    add_rule(&pool, OF, 10, 110, false).await.unwrap();
    add_rule(&pool, OF, 10, 111, false).await.unwrap();

    give(&pool, OF, USER, 7).await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [105]);

    give(&pool, OF, USER, 12).await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [110, 111]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_lower_value_takes_the_roles_above_it_away(pool: PgPool) {
    add_rule(&pool, OF, 5, 105, true).await.unwrap();
    add_rule(&pool, OF, 10, 110, false).await.unwrap();
    add_rule(&pool, OF, 20, 120, false).await.unwrap();

    give(&pool, OF, USER, 20).await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [105, 120]);

    give(&pool, OF, USER, 12).await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [105, 110]);

    give(&pool, OF, USER, 4).await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), NONE);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_same_value_twice_changes_nothing(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    add_rule(&pool, OF, 5, 105, true).await.unwrap();
    add_rule(&pool, OF, 10, 110, false).await.unwrap();

    give(&pool, OF, USER, 12).await.unwrap();
    let first = stamped_grants(&pool).await.unwrap();
    assert_eq!(first.len(), 2);
    let role_tasks = take_tasks::<Value>(&pool, ROLE_TASK).await.unwrap();
    assert_eq!(role_tasks.len(), 1);

    give(&pool, OF, USER, 12).await.unwrap();

    assert_eq!(stamped_grants(&pool).await.unwrap(), first);
    assert_eq!(take_tasks::<Value>(&pool, ROLE_TASK).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_young_account_is_looked_at_again_later(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    add_rule(&pool, OF, 10, 110, true).await.unwrap();
    let young = created_days_ago(6).unwrap();
    let young_and_short = young + 1;

    give(&pool, OF, young_and_short, 9).await.unwrap();
    assert_eq!(take_tasks::<MemberPayload>(&pool, MEMBER).await.unwrap(), []);

    give(&pool, OF, young, 12).await.unwrap();
    give(&pool, OF, young, 12).await.unwrap();
    give(&pool, OF, USER, 12).await.unwrap();

    assert_eq!(roles_of(&pool, OF, young).await.unwrap(), NONE);
    assert_eq!(roles_of(&pool, OF, young_and_short).await.unwrap(), NONE);
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [110]);

    let payload = MemberPayload {
        guild: GUILD,
        user: young,
        stat: OF.stat.to_owned(),
        attempt: 0,
    };
    let due = eligible_at(UserId::new(as_u64(young))).as_microsecond();
    assert_eq!(take_tasks::<MemberPayload>(&pool, MEMBER).await.unwrap(), [(
        payload, due
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_server_sets_its_own_account_age(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    add_rule(&pool, OF, 10, 110, true).await.unwrap();
    let (fresh, older) =
        (created_days_ago(0).unwrap(), created_days_ago(20).unwrap());

    set_account_age(&pool, GUILD, 0).await.unwrap();
    give(&pool, OF, fresh, 12).await.unwrap();
    assert_eq!(roles_of(&pool, OF, fresh).await.unwrap(), [110]);

    set_account_age(&pool, GUILD, 30).await.unwrap();
    give(&pool, OF, older, 12).await.unwrap();
    assert_eq!(roles_of(&pool, OF, older).await.unwrap(), NONE);

    give(&pool, OF, fresh, 12).await.unwrap();
    assert_eq!(roles_of(&pool, OF, fresh).await.unwrap(), [110], "kept");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn other_guilds_slots_and_stats_are_left_alone(pool: PgPool) {
    let other_guild = StatRef { guild: GuildId::new(11), ..OF };
    let other_slot = StatRef { slot: Slot::Maria, ..OF };
    let other_stat = StatRef { stat: "arcade.pie", ..OF };
    register_apps(&pool).await.unwrap();
    for (of, role) in [(OF, 1), (other_guild, 2), (other_slot, 3), (other_stat, 4)] {
        add_rule(&pool, of, 10, role, true).await.unwrap();
    }
    let zayden = || "zayden".to_owned();
    let maria = || "maria".to_owned();

    give(&pool, OF, USER, 12).await.unwrap();
    assert_eq!(all_grants(&pool).await.unwrap(), [(10, zayden(), 1)]);

    for of in [other_guild, other_slot, other_stat] {
        give(&pool, of, USER, 12).await.unwrap();
    }
    give(&pool, OF, USER, 0).await.unwrap();

    assert_eq!(all_grants(&pool).await.unwrap(), [
        (10, maria(), 3),
        (10, zayden(), 4),
        (11, zayden(), 2)
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_second_decision_waits_and_builds_on_the_first(pool: PgPool) {
    // No default application: queueing the same role task would serialise the two
    // transactions even without the rule lock.
    add_rule(&pool, OF, 5, 105, false).await.unwrap();
    add_rule(&pool, OF, 10, 110, false).await.unwrap();
    score(&pool, OF, USER, 7).await.unwrap();

    let mut first = pool.begin().await.unwrap();
    decide(&mut first).await.unwrap();
    assert_eq!(roles_of(&mut *first, OF, USER).await.unwrap(), [105]);
    score(&pool, OF, USER, 5).await.unwrap();

    let other = pool.clone();
    let mut second = tokio::spawn(async move {
        let mut tx = other.begin().await?;
        decide(&mut tx).await?;
        tx.commit().await
    });
    assert!(
        timeout(Duration::from_millis(500), &mut second).await.is_err(),
        "the second transaction did not wait for the first"
    );

    first.commit().await.unwrap();
    second.await.unwrap().unwrap();

    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [110]);
}
