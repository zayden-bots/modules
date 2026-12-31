use jiff::civil::date;
use party::settings::{self, PartySettings};
use party::trivia::config;
use party::{PartyError, PromptKind, TriviaSettings};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

const GUILD: i64 = 1;
const SLOT: Slot = Slot::Zayden;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_disabled_kinds_round_trips_and_keeps_qotd(pool: PgPool) {
    settings::set_qotd(&pool, GUILD, SLOT, Some(5), Some(7), BY).await.unwrap();
    settings::set_disabled_kinds(
        &pool,
        GUILD,
        SLOT,
        &[PromptKind::Trivia, PromptKind::Dare, PromptKind::Trivia],
        BY,
    )
    .await
    .unwrap();

    let got = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert_eq!(got.disabled_kinds, vec![PromptKind::Dare, PromptKind::Trivia]);
    assert_eq!(got.qotd_channel_id, Some(5));
    assert_eq!(got.qotd_hour_utc, Some(7));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_qotd_keeps_kinds_and_last_posted(pool: PgPool) {
    settings::set_disabled_kinds(&pool, GUILD, SLOT, &[PromptKind::Joke], BY)
        .await
        .unwrap();
    let today = date(2026, 1, 2);
    assert!(settings::mark_qotd_posted(&pool, GUILD, SLOT, today).await.unwrap());

    settings::set_qotd(&pool, GUILD, SLOT, Some(5), Some(7), BY).await.unwrap();

    let got = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert_eq!(got.disabled_kinds, vec![PromptKind::Joke]);
    assert_eq!(got.qotd_last_posted, Some(today));
    assert_eq!(got.qotd_channel_id, Some(5));
    assert_eq!(got.qotd_hour_utc, Some(7));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_qotd_rejects_bad_input(pool: PgPool) {
    let hour = settings::set_qotd(&pool, GUILD, SLOT, Some(5), Some(24), BY).await;
    assert!(matches!(hour, Err(PartyError::InvalidQotdHour)));
    let negative =
        settings::set_qotd(&pool, GUILD, SLOT, Some(5), Some(-1), BY).await;
    assert!(matches!(negative, Err(PartyError::InvalidQotdHour)));
    let channel = settings::set_qotd(&pool, GUILD, SLOT, Some(0), Some(5), BY).await;
    assert!(matches!(
        channel,
        Err(PartyError::UnknownValue { field: "channel", .. })
    ));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn clearing_channel_keeps_hour(pool: PgPool) {
    settings::set_qotd(&pool, GUILD, SLOT, Some(5), Some(7), BY).await.unwrap();
    settings::set_qotd(&pool, GUILD, SLOT, None, Some(5), BY).await.unwrap();

    let got = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert_eq!(got.qotd_channel_id, None);
    assert_eq!(got.qotd_hour_utc, Some(5));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn review_correct_defaults_off_and_round_trips(pool: PgPool) {
    let default = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert!(!default.trivia.review_correct);

    let on = TriviaSettings { review_correct: true, ..TriviaSettings::default() };
    config::save(&pool, GUILD, SLOT, &on, BY).await.unwrap();
    let saved = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert!(saved.trivia.review_correct);

    let mut upserted = PartySettings::empty(GUILD, SLOT);
    upserted.trivia.review_correct = true;
    settings::upsert(&pool, &upserted).await.unwrap();
    let read = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert!(read.trivia.review_correct);

    upserted.trivia.review_correct = false;
    settings::upsert(&pool, &upserted).await.unwrap();
    let read = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert!(!read.trivia.review_correct);
}
