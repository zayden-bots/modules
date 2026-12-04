use arcade::settings::{self, ArcadeConfig, ConfigCache};
use arcade::{ArcadeError, counting};
use sqlx::PgPool;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn load_defaults(pool: PgPool) {
    assert_eq!(settings::load(&pool, 1).await.unwrap(), ArcadeConfig::default());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_pie_channel_is_idempotent(pool: PgPool) {
    assert_eq!(settings::add_pie_channel(&pool, 1, 10).await.unwrap(), [10]);
    assert_eq!(settings::add_pie_channel(&pool, 1, 20).await.unwrap(), [10, 20]);
    assert_eq!(settings::add_pie_channel(&pool, 1, 10).await.unwrap(), [10, 20]);
    assert_eq!(settings::load(&pool, 1).await.unwrap().pie_channel_ids, [10, 20]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn eleventh_channel_is_rejected(pool: PgPool) {
    for channel in 1..=10 {
        settings::add_pie_channel(&pool, 1, channel).await.unwrap();
    }
    let result = settings::add_pie_channel(&pool, 1, 11).await;
    assert!(matches!(result, Err(ArcadeError::TooManyPieChannels)));
    assert_eq!(settings::add_pie_channel(&pool, 1, 3).await.unwrap().len(), 10);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn remove_pie_channel(pool: PgPool) {
    assert_eq!(
        settings::remove_pie_channel(&pool, 1, 10).await.unwrap(),
        Vec::<i64>::new()
    );
    settings::add_pie_channel(&pool, 1, 10).await.unwrap();
    settings::add_pie_channel(&pool, 1, 20).await.unwrap();
    assert_eq!(settings::remove_pie_channel(&pool, 1, 10).await.unwrap(), [20]);
    assert_eq!(settings::remove_pie_channel(&pool, 1, 10).await.unwrap(), [20]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pie_rate_validation(pool: PgPool) {
    assert!(matches!(
        settings::set_pie_rate(&pool, 1, 101).await,
        Err(ArcadeError::InvalidRate)
    ));
    assert!(matches!(
        settings::set_pie_rate(&pool, 1, -1).await,
        Err(ArcadeError::InvalidRate)
    ));
    settings::set_pie_rate(&pool, 1, 100).await.unwrap();
    assert_eq!(settings::load(&pool, 1).await.unwrap().pie_rate, 100);
    settings::set_pie_rate(&pool, 1, 0).await.unwrap();
    assert_eq!(settings::load(&pool, 1).await.unwrap().pie_rate, 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn load_reflects_counting_channel(pool: PgPool) {
    counting::set_channel(&pool, 1, 77).await.unwrap();
    assert_eq!(
        settings::load(&pool, 1).await.unwrap().counting_channel_id,
        Some(77)
    );
    counting::disable(&pool, 1).await.unwrap();
    assert_eq!(settings::load(&pool, 1).await.unwrap().counting_channel_id, None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn cache_serves_until_invalidated(pool: PgPool) {
    let cache = ConfigCache::new();
    assert_eq!(*cache.get(&pool, 1).await.unwrap(), ArcadeConfig::default());

    settings::set_pie_rate(&pool, 1, 40).await.unwrap();
    assert_eq!(cache.get(&pool, 1).await.unwrap().pie_rate, 0);

    cache.invalidate(1).await;
    assert_eq!(cache.get(&pool, 1).await.unwrap().pie_rate, 40);
}
