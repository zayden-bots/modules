use jiff::civil::date;
use party::settings::{self, PartySettings};
use party::trivia::config;
use party::{PartyError, PromptKind, TriviaSettings};
use sqlx::PgPool;
use zayden_app::applications::Slot;

const GUILD: i64 = 1;
const SLOT: Slot = Slot::Zayden;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_disabled_kinds_round_trips_and_keeps_qotd(pool: PgPool) {
    settings::set_qotd(&pool, GUILD, SLOT, Some(5), Some(7)).await.unwrap();
    settings::set_disabled_kinds(&pool, GUILD, SLOT, &[
        PromptKind::Trivia,
        PromptKind::Dare,
        PromptKind::Trivia,
    ])
    .await
    .unwrap();

    let got = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert_eq!(got.disabled_kinds, vec![PromptKind::Dare, PromptKind::Trivia]);
    assert_eq!(got.qotd_channel_id, Some(5));
    assert_eq!(got.qotd_hour_utc, Some(7));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_qotd_keeps_kinds_and_last_posted(pool: PgPool) {
    settings::set_disabled_kinds(&pool, GUILD, SLOT, &[PromptKind::Joke])
        .await
        .unwrap();
    let today = date(2026, 1, 2);
    assert!(settings::mark_qotd_posted(&pool, GUILD, SLOT, today).await.unwrap());

    settings::set_qotd(&pool, GUILD, SLOT, Some(5), Some(7)).await.unwrap();

    let got = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert_eq!(got.disabled_kinds, vec![PromptKind::Joke]);
    assert_eq!(got.qotd_last_posted, Some(today));
    assert_eq!(got.qotd_channel_id, Some(5));
    assert_eq!(got.qotd_hour_utc, Some(7));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_qotd_rejects_bad_input(pool: PgPool) {
    let hour = settings::set_qotd(&pool, GUILD, SLOT, Some(5), Some(24)).await;
    assert!(matches!(hour, Err(PartyError::InvalidQotdHour)));
    let negative = settings::set_qotd(&pool, GUILD, SLOT, Some(5), Some(-1)).await;
    assert!(matches!(negative, Err(PartyError::InvalidQotdHour)));
    let channel = settings::set_qotd(&pool, GUILD, SLOT, Some(0), Some(5)).await;
    assert!(matches!(
        channel,
        Err(PartyError::UnknownValue { field: "channel", .. })
    ));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn clearing_channel_keeps_hour(pool: PgPool) {
    settings::set_qotd(&pool, GUILD, SLOT, Some(5), Some(7)).await.unwrap();
    settings::set_qotd(&pool, GUILD, SLOT, None, Some(5)).await.unwrap();

    let got = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert_eq!(got.qotd_channel_id, None);
    assert_eq!(got.qotd_hour_utc, Some(5));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn review_correct_defaults_off_and_round_trips(pool: PgPool) {
    let default = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert!(!default.trivia.review_correct);

    let on = TriviaSettings { review_correct: true, ..TriviaSettings::default() };
    config::save(&pool, GUILD, SLOT, &on).await.unwrap();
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

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn writes_leave_the_old_role_columns_alone(pool: PgPool) {
    settings::set_qotd(&pool, GUILD, SLOT, Some(5), Some(7)).await.unwrap();
    sqlx::query!(
        "UPDATE party_settings
        SET trivia_weekly_role_id = 55, trivia_monthly_role_id = 56
        WHERE guild_id = $1",
        GUILD
    )
    .execute(&pool)
    .await
    .unwrap();

    config::save(&pool, GUILD, SLOT, &TriviaSettings::default()).await.unwrap();
    settings::upsert(&pool, &PartySettings::empty(GUILD, SLOT)).await.unwrap();

    let row = sqlx::query!(
        "SELECT trivia_weekly_role_id, trivia_monthly_role_id FROM party_settings
        WHERE guild_id = $1",
        GUILD
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (row.trivia_weekly_role_id, row.trivia_monthly_role_id),
        (Some(55), Some(56))
    );
}
