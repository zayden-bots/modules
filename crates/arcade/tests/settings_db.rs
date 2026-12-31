use arcade::ArcadeError;
use arcade::settings::{self, ArcadeConfig, ConfigCache};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn load_defaults(pool: PgPool) {
    assert_eq!(settings::load(&pool, 1).await.unwrap(), ArcadeConfig::default());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_pie_channel_is_idempotent(pool: PgPool) {
    assert_eq!(settings::add_pie_channel(&pool, 1, 10, BY).await.unwrap(), [10]);
    assert_eq!(settings::add_pie_channel(&pool, 1, 20, BY).await.unwrap(), [10, 20]);
    assert_eq!(settings::add_pie_channel(&pool, 1, 10, BY).await.unwrap(), [10, 20]);
    assert_eq!(settings::load(&pool, 1).await.unwrap().pie_channel_ids, [10, 20]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn eleventh_channel_is_rejected(pool: PgPool) {
    for channel in 1..=10 {
        settings::add_pie_channel(&pool, 1, channel, BY).await.unwrap();
    }
    let result = settings::add_pie_channel(&pool, 1, 11, BY).await;
    assert!(matches!(result, Err(ArcadeError::TooManyPieChannels)));
    assert_eq!(settings::add_pie_channel(&pool, 1, 3, BY).await.unwrap().len(), 10);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn remove_pie_channel(pool: PgPool) {
    assert_eq!(
        settings::remove_pie_channel(&pool, 1, 10, BY).await.unwrap(),
        Vec::<i64>::new()
    );
    settings::add_pie_channel(&pool, 1, 10, BY).await.unwrap();
    settings::add_pie_channel(&pool, 1, 20, BY).await.unwrap();
    assert_eq!(settings::remove_pie_channel(&pool, 1, 10, BY).await.unwrap(), [20]);
    assert_eq!(settings::remove_pie_channel(&pool, 1, 10, BY).await.unwrap(), [20]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pie_rate_validation(pool: PgPool) {
    assert!(matches!(
        settings::set_pie_rate(&pool, 1, 101, BY).await,
        Err(ArcadeError::InvalidRate)
    ));
    assert!(matches!(
        settings::set_pie_rate(&pool, 1, -1, BY).await,
        Err(ArcadeError::InvalidRate)
    ));
    settings::set_pie_rate(&pool, 1, 100, BY).await.unwrap();
    assert_eq!(settings::load(&pool, 1).await.unwrap().pie_rate, 100);
    settings::set_pie_rate(&pool, 1, 0, BY).await.unwrap();
    assert_eq!(settings::load(&pool, 1).await.unwrap().pie_rate, 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn cache_serves_until_invalidated(pool: PgPool) {
    let cache = ConfigCache::new();
    assert_eq!(*cache.get(&pool, 1).await.unwrap(), ArcadeConfig::default());

    settings::set_pie_rate(&pool, 1, 40, BY).await.unwrap();
    assert_eq!(cache.get(&pool, 1).await.unwrap().pie_rate, 0);

    cache.invalidate(1).await;
    assert_eq!(cache.get(&pool, 1).await.unwrap().pie_rate, 40);
}
