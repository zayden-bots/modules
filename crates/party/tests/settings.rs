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

const fn qotd_row(
    guild_id: i64,
    application_id: i64,
    channel: Option<i64>,
    hour: Option<i16>,
    last_posted: Option<jiff::civil::Date>,
) -> PartySettings {
    let mut row = PartySettings::empty(guild_id, application_id);
    row.qotd_channel_id = channel;
    row.qotd_hour_utc = hour;
    row.qotd_last_posted = last_posted;
    row
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn list_qotd_filters_application_and_unset(pool: PgPool) {
    let mut disabled = qotd_row(6, 2, Some(10), Some(5), None);
    disabled.disabled_kinds = vec![PromptKind::Qotd];
    for row in [
        qotd_row(1, 2, Some(10), Some(5), None),
        qotd_row(3, 2, Some(10), None, None),
        qotd_row(4, 2, None, Some(5), None),
        qotd_row(5, 9, Some(10), Some(5), None),
        disabled,
    ] {
        settings::upsert(&pool, &row).await.unwrap();
    }

    let got = settings::list_qotd(&pool, 2).await.unwrap();
    let guilds: Vec<i64> = got.iter().map(|row| row.guild_id).collect();
    assert_eq!(guilds, [1, 6]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn claim_once_per_day(pool: PgPool) {
    settings::upsert(&pool, &qotd_row(1, 2, Some(10), Some(5), None)).await.unwrap();
    let day = jiff::civil::date(2026, 12, 3);
    let next = jiff::civil::date(2026, 12, 4);

    assert!(settings::claim_qotd(&pool, 1, 2, day).await.unwrap());
    assert!(!settings::claim_qotd(&pool, 1, 2, day).await.unwrap());
    assert!(settings::claim_qotd(&pool, 1, 2, next).await.unwrap());
    let got = settings::get(&pool, 1, 2).await.unwrap();
    assert_eq!(got.qotd_last_posted, Some(next));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn claim_without_row_is_false(pool: PgPool) {
    let day = jiff::civil::date(2026, 12, 3);
    assert!(!settings::claim_qotd(&pool, 1, 2, day).await.unwrap());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn release_restores_previous(pool: PgPool) {
    let before = jiff::civil::date(2026, 12, 2);
    let day = jiff::civil::date(2026, 12, 3);
    settings::upsert(&pool, &qotd_row(1, 2, Some(10), Some(5), Some(before)))
        .await
        .unwrap();

    assert!(settings::claim_qotd(&pool, 1, 2, day).await.unwrap());
    settings::release_qotd(&pool, 1, 2, day, Some(before)).await.unwrap();
    let got = settings::get(&pool, 1, 2).await.unwrap();
    assert_eq!(got.qotd_last_posted, Some(before));

    settings::upsert(&pool, &qotd_row(3, 2, Some(10), Some(5), None)).await.unwrap();
    assert!(settings::claim_qotd(&pool, 3, 2, day).await.unwrap());
    settings::release_qotd(&pool, 3, 2, day, None).await.unwrap();
    let got = settings::get(&pool, 3, 2).await.unwrap();
    assert_eq!(got.qotd_last_posted, None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn release_ignores_other_dates(pool: PgPool) {
    let later = jiff::civil::date(2026, 12, 5);
    settings::upsert(&pool, &qotd_row(1, 2, Some(10), Some(5), Some(later)))
        .await
        .unwrap();

    let day = jiff::civil::date(2026, 12, 3);
    settings::release_qotd(&pool, 1, 2, day, None).await.unwrap();
    let got = settings::get(&pool, 1, 2).await.unwrap();
    assert_eq!(got.qotd_last_posted, Some(later));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn mark_posted_sets_date(pool: PgPool) {
    let day = jiff::civil::date(2026, 12, 3);
    assert!(!settings::mark_qotd_posted(&pool, 1, 2, day).await.unwrap());

    let mut row = qotd_row(1, 2, Some(10), Some(5), None);
    row.disabled_kinds = vec![PromptKind::Dare];
    settings::upsert(&pool, &row).await.unwrap();

    assert!(settings::mark_qotd_posted(&pool, 1, 2, day).await.unwrap());
    row.qotd_last_posted = Some(day);
    assert_eq!(settings::get(&pool, 1, 2).await.unwrap(), row);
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
