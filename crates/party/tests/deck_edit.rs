mod common;

use common::{globals, new_prompt};
use party::deck::{self, Review, Source};
use party::{NewPrompt, PartyError, PromptKind, Rating, Trivia};
use sqlx::PgPool;

const KIND: PromptKind = PromptKind::Truth;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_is_pending_and_trimmed(pool: PgPool) {
    let prompt = deck::add(&pool, 1, Rating::Teen, KIND, new_prompt("  hi  "), 9)
        .await
        .unwrap();
    assert_eq!(prompt.body, "hi");

    let entries = deck::list(&pool, 1, Rating::Teen, KIND).await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].review, Review::Pending);
    assert_eq!(entries[0].source, Source::Custom);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_rejects_invalid_input(pool: PgPool) {
    let long =
        deck::add(&pool, 1, Rating::Teen, KIND, new_prompt(&"x".repeat(501)), 9)
            .await;
    assert!(matches!(long, Err(PartyError::InvalidBody)));

    let no_choices =
        deck::add(&pool, 1, Rating::Teen, PromptKind::Trivia, new_prompt("q"), 9)
            .await;
    assert!(matches!(no_choices, Err(PartyError::InvalidTrivia)));

    let unexpected = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        NewPrompt {
            body: "q".to_owned(),
            trivia: Some(Trivia {
                choices: vec!["a".to_owned(), "b".to_owned()],
                answer: 0,
            }),
        },
        9,
    )
    .await;
    assert!(matches!(unexpected, Err(PartyError::UnexpectedTrivia)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn replace_twice_keeps_one_row(pool: PgPool) {
    let ids = globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();
    deck::replace(&pool, 1, Rating::Teen, ids[0], new_prompt("first"), 9)
        .await
        .unwrap();
    deck::replace(&pool, 1, Rating::Teen, ids[0], new_prompt("second"), 9)
        .await
        .unwrap();

    let entries = deck::list(&pool, 1, Rating::Teen, KIND).await.unwrap();
    let replacements: Vec<_> = entries
        .iter()
        .filter(|entry| matches!(entry.source, Source::Replacement { .. }))
        .collect();
    assert_eq!(replacements.len(), 1);
    assert_eq!(replacements[0].prompt.body, "second");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn replace_validates_target(pool: PgPool) {
    let ids = globals(&pool, &[(Rating::Adult, KIND, "global")]).await.unwrap();
    let wrong_rating =
        deck::replace(&pool, 1, Rating::Teen, ids[0], new_prompt("x"), 9).await;
    assert!(matches!(wrong_rating, Err(PartyError::NotFound)));

    let custom =
        deck::add(&pool, 1, Rating::Teen, KIND, new_prompt("c"), 9).await.unwrap();
    let guild_row =
        deck::replace(&pool, 1, Rating::Teen, custom.id, new_prompt("x"), 9).await;
    assert!(matches!(guild_row, Err(PartyError::NotFound)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn hidden_round_trips(pool: PgPool) {
    let ids = globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();

    deck::set_hidden(&pool, 1, Rating::Teen, ids[0], true).await.unwrap();
    let entries = deck::list(&pool, 1, Rating::Teen, KIND).await.unwrap();
    assert!(entries[0].hidden);

    deck::set_hidden(&pool, 1, Rating::Teen, ids[0], false).await.unwrap();
    let entries = deck::list(&pool, 1, Rating::Teen, KIND).await.unwrap();
    assert!(!entries[0].hidden);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_active_rejects_globals(pool: PgPool) {
    let ids = globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();
    let result = deck::set_active(&pool, 1, Rating::Teen, ids[0], false).await;
    assert!(matches!(result, Err(PartyError::NotFound)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn list_flags_hidden_and_replaced(pool: PgPool) {
    let ids = globals(&pool, &[
        (Rating::Teen, KIND, "hidden"),
        (Rating::Teen, KIND, "replaced"),
    ])
    .await
    .unwrap();
    deck::set_hidden(&pool, 1, Rating::Teen, ids[0], true).await.unwrap();
    let replacement =
        deck::replace(&pool, 1, Rating::Teen, ids[1], new_prompt("mine"), 9)
            .await
            .unwrap();

    let entries = deck::list(&pool, 1, Rating::Teen, KIND).await.unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].source, Source::Global);
    assert!(entries[0].hidden);
    assert_eq!(entries[0].replaced_by, None);
    assert!(!entries[1].hidden);
    assert_eq!(entries[1].replaced_by, Some(replacement.id));
    assert_eq!(entries[2].source, Source::Replacement { replaces: ids[1] });

    let other = deck::list(&pool, 2, Rating::Teen, KIND).await.unwrap();
    assert_eq!(other.len(), 2);
    assert!(other.iter().all(|entry| !entry.hidden && entry.replaced_by.is_none()));
}
