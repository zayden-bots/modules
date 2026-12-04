use jiff::civil::date;
use party::{PartyError, PromptKind, settings};
use sqlx::PgPool;

const GUILD: i64 = 1;
const APP: i64 = 2;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_disabled_kinds_round_trips_and_keeps_qotd(pool: PgPool) {
    settings::set_qotd(&pool, GUILD, APP, Some(5), Some(7)).await.unwrap();
    settings::set_disabled_kinds(&pool, GUILD, APP, &[
        PromptKind::Trivia,
        PromptKind::Dare,
        PromptKind::Trivia,
    ])
    .await
    .unwrap();

    let got = settings::get(&pool, GUILD, APP).await.unwrap();
    assert_eq!(got.disabled_kinds, vec![PromptKind::Dare, PromptKind::Trivia]);
    assert_eq!(got.qotd_channel_id, Some(5));
    assert_eq!(got.qotd_hour_utc, Some(7));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_qotd_keeps_kinds_and_last_posted(pool: PgPool) {
    settings::set_disabled_kinds(&pool, GUILD, APP, &[PromptKind::Joke])
        .await
        .unwrap();
    let today = date(2026, 1, 2);
    assert!(settings::mark_qotd_posted(&pool, GUILD, APP, today).await.unwrap());

    settings::set_qotd(&pool, GUILD, APP, Some(5), Some(7)).await.unwrap();

    let got = settings::get(&pool, GUILD, APP).await.unwrap();
    assert_eq!(got.disabled_kinds, vec![PromptKind::Joke]);
    assert_eq!(got.qotd_last_posted, Some(today));
    assert_eq!(got.qotd_channel_id, Some(5));
    assert_eq!(got.qotd_hour_utc, Some(7));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_qotd_rejects_bad_input(pool: PgPool) {
    let hour = settings::set_qotd(&pool, GUILD, APP, Some(5), Some(24)).await;
    assert!(matches!(hour, Err(PartyError::InvalidQotdHour)));
    let negative = settings::set_qotd(&pool, GUILD, APP, Some(5), Some(-1)).await;
    assert!(matches!(negative, Err(PartyError::InvalidQotdHour)));
    let channel = settings::set_qotd(&pool, GUILD, APP, Some(0), Some(5)).await;
    assert!(matches!(
        channel,
        Err(PartyError::UnknownValue { field: "channel", .. })
    ));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn clearing_channel_keeps_hour(pool: PgPool) {
    settings::set_qotd(&pool, GUILD, APP, Some(5), Some(7)).await.unwrap();
    settings::set_qotd(&pool, GUILD, APP, None, Some(5)).await.unwrap();

    let got = settings::get(&pool, GUILD, APP).await.unwrap();
    assert_eq!(got.qotd_channel_id, None);
    assert_eq!(got.qotd_hour_utc, Some(5));
}
