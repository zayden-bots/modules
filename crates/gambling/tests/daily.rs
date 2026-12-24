#[path = "common/wallet.rs"]
mod wallet;

use gambling::commands::daily::DailyManager;
use jiff::civil::Date;
use sqlx::PgPool;
use wallet::{USER, raw, wallet};
use zayden_app::applications::Slot;

/// The stored day of the last claim and the prestige; `None` for a new member.
async fn row(pool: &PgPool) -> sqlx::Result<Option<(Date, i64)>> {
    let row = DailyManager::daily_row(pool, Slot::Zayden, USER).await?;
    Ok(row.map(|row| (row.daily.to_jiff(), row.prestige)))
}

async fn claim(pool: &PgPool) -> sqlx::Result<bool> {
    DailyManager::claim_daily(pool, Slot::Zayden, USER, 1_000).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_member_without_a_mine_is_known(pool: PgPool) {
    wallet(&pool, USER, 100).await.unwrap();
    let (before, prestige) = row(&pool).await.unwrap().unwrap();
    assert_eq!(prestige, 0);

    assert!(claim(&pool).await.unwrap());
    let (after, _) = row(&pool).await.unwrap().unwrap();
    assert!(after > before, "the command sees that today's was claimed");
    assert!(!claim(&pool).await.unwrap());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_new_member_can_claim_once(pool: PgPool) {
    zayden_app::parents::ensure_user(&pool, raw(USER), "new").await.unwrap();
    assert_eq!(row(&pool).await.unwrap(), None);

    assert!(claim(&pool).await.unwrap());
    assert!(!claim(&pool).await.unwrap());
    assert!(row(&pool).await.unwrap().is_some());
}
