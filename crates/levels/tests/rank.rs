use levels::RankRow;
use serenity::all::UserId;
use sqlx::PgPool;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn user_rank_for_missing_user_is_none(pool: PgPool) {
    let rank = RankRow::user_rank(&pool, UserId::new(42)).await;

    assert!(matches!(rank, Ok(None)));
}
