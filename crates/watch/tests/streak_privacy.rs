use serenity::all::UserId;
use sqlx::PgPool;
use watch::commands::streak::may_see;

const VIEWER: UserId = UserId::new(1);
const TARGET: UserId = UserId::new(2);

async fn choose(pool: &PgPool, allowed: bool) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    zayden_app::privacy::set(&mut conn, 2, &[("profile.jellyfin", allowed)]).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn someone_elses_streak_needs_their_choice(pool: PgPool) {
    assert!(may_see(&pool, TARGET, TARGET).await.unwrap());
    assert!(!may_see(&pool, VIEWER, TARGET).await.unwrap());

    choose(&pool, true).await.unwrap();
    assert!(may_see(&pool, VIEWER, TARGET).await.unwrap());

    choose(&pool, false).await.unwrap();
    assert!(!may_see(&pool, VIEWER, TARGET).await.unwrap());
}
