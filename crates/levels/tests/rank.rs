use levels::RankRow;
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_app::applications::Slot;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn user_rank_for_missing_user_is_none(pool: PgPool) {
    let rank = RankRow::user_rank(&pool, Slot::Zayden, UserId::new(42)).await;

    assert!(matches!(rank, Ok(None)));
}
