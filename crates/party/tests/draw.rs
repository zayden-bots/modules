mod common;

use party::draw::draw;
use party::settings::PartySettings;
use party::{PartyError, PartyState, PromptKind, Rating, deck};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

const GUILD: i64 = 1;
const SLOT: Slot = Slot::Zayden;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn draws_teen_rows_with_window(pool: PgPool) {
    common::globals(&pool, &[
        (Rating::Teen, PromptKind::Joke, "one"),
        (Rating::Teen, PromptKind::Joke, "two"),
        (Rating::Adult, PromptKind::Joke, "adult"),
    ])
    .await
    .unwrap();
    let state = PartyState::new(Rating::Teen);

    let first = draw(&state, &pool, GUILD, SLOT, PromptKind::Joke).await.unwrap();
    let second = draw(&state, &pool, GUILD, SLOT, PromptKind::Joke).await.unwrap();
    assert_ne!(first.id, second.id);
    for prompt in [first, second] {
        assert_eq!(prompt.rating, Rating::Teen);
        assert_ne!(prompt.body, "adult");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn disabled_kind_is_rejected(pool: PgPool) {
    common::globals(&pool, &[(Rating::Teen, PromptKind::Joke, "one")])
        .await
        .unwrap();
    let state = PartyState::new(Rating::Teen);
    let mut settings = PartySettings::empty(GUILD, SLOT);
    settings.disabled_kinds = vec![PromptKind::Joke];
    state.settings.put(&pool, settings).await.unwrap();

    let result = draw(&state, &pool, GUILD, SLOT, PromptKind::Joke).await;
    assert!(matches!(result, Err(PartyError::KindDisabled(PromptKind::Joke))));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn empty_kind_is_reported(pool: PgPool) {
    let state = PartyState::new(Rating::Teen);
    let result = draw(&state, &pool, GUILD, SLOT, PromptKind::Fortune).await;
    assert!(matches!(result, Err(PartyError::EmptyDeck(PromptKind::Fortune))));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn adult_state_skips_teen_rows(pool: PgPool) {
    common::globals(&pool, &[(Rating::Teen, PromptKind::Joke, "teen")])
        .await
        .unwrap();
    let state = PartyState::new(Rating::Adult);
    let result = draw(&state, &pool, GUILD, SLOT, PromptKind::Joke).await;
    assert!(matches!(result, Err(PartyError::EmptyDeck(PromptKind::Joke))));

    let added = deck::add(
        &pool,
        GUILD,
        Rating::Adult,
        PromptKind::Joke,
        common::new_prompt("custom"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();
    let drawn = draw(&state, &pool, GUILD, SLOT, PromptKind::Joke).await.unwrap();
    assert_eq!(drawn.id, added.id);
}
