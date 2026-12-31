use deadlock::db::squad_channel::{delete, select, targets_for, upsert};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("squad_targets"))]
async fn targets_need_squad_membership_a_presence_and_the_module(pool: PgPool) {
    let targets = targets_for(&pool, 10).await.unwrap();

    let guilds: Vec<(i64, i64, u64)> = targets
        .iter()
        .map(|target| {
            (target.guild_id, target.channel_id, target.application_id.get())
        })
        .collect();

    assert_eq!(guilds, vec![(1, 101, 1000), (2, 102, 1000), (6, 106, 2000)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("squad_targets"))]
async fn targets_are_per_member(pool: PgPool) {
    let targets = targets_for(&pool, 11).await.unwrap();

    let guilds: Vec<i64> = targets.iter().map(|target| target.guild_id).collect();

    assert_eq!(guilds, vec![1]);
    assert!(targets_for(&pool, 12).await.unwrap().is_empty());
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("squad_targets"))]
async fn saving_the_channel_again_moves_it(pool: PgPool) {
    upsert(&pool, 1, 999, BY).await.unwrap();

    let moved = select(&pool, 1).await.unwrap().unwrap();
    assert_eq!((moved.guild_id, moved.channel_id), (1, 999));
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("squad_targets"))]
async fn deleting_the_channel_reports_whether_it_existed(pool: PgPool) {
    assert!(delete(&pool, 1, BY).await.unwrap());
    assert!(!delete(&pool, 1, BY).await.unwrap());
    assert!(select(&pool, 1).await.unwrap().is_none());
}
