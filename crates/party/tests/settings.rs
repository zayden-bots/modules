use party::PromptKind;
use party::settings::{self, PartySettings, SettingsCache};
use sqlx::PgPool;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn missing_row_is_empty(pool: PgPool) {
    let got = settings::get(&pool, 1, 2).await.unwrap();
    assert_eq!(got, PartySettings::empty(1, 2));
    assert!(got.is_enabled(PromptKind::Truth));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn upsert_round_trips(pool: PgPool) {
    let mut expected = PartySettings::empty(1, 2);
    expected.disabled_kinds = vec![PromptKind::Dare, PromptKind::EightBall];
    expected.qotd_channel_id = Some(55);
    expected.qotd_hour_utc = Some(13);
    expected.qotd_last_posted = Some(jiff::civil::date(2026, 12, 3));

    settings::upsert(&pool, &expected).await.unwrap();
    let got = settings::get(&pool, 1, 2).await.unwrap();
    assert_eq!(got, expected);
    assert!(!got.is_enabled(PromptKind::Dare));
    assert!(got.is_enabled(PromptKind::Truth));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn put_invalidates_cache(pool: PgPool) {
    let cache = SettingsCache::new();
    let before = cache.get(&pool, 1, 2).await.unwrap();
    assert_eq!(*before, PartySettings::empty(1, 2));

    let mut updated = PartySettings::empty(1, 2);
    updated.qotd_channel_id = Some(7);
    cache.put(&pool, updated.clone()).await.unwrap();

    let after = cache.get(&pool, 1, 2).await.unwrap();
    assert_eq!(*after, updated);
}
