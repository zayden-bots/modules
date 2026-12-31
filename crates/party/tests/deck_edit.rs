mod common;

use common::{globals, new_prompt};
use party::deck::{self, Review, Source};
use party::{NewPrompt, PartyError, PromptKind, Rating, Trivia};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

const KIND: PromptKind = PromptKind::Truth;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_is_pending_and_trimmed(pool: PgPool) {
    let prompt = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        new_prompt("  hi  "),
        Slot::Zayden,
        BY,
    )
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
    let long = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        new_prompt(&"x".repeat(501)),
        Slot::Zayden,
        BY,
    )
    .await;
    assert!(matches!(long, Err(PartyError::InvalidBody)));

    let no_choices = deck::add(
        &pool,
        1,
        Rating::Teen,
        PromptKind::Trivia,
        new_prompt("q"),
        Slot::Zayden,
        BY,
    )
    .await;
    assert!(matches!(no_choices, Err(PartyError::InvalidTrivia)));

    let unexpected = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        NewPrompt {
            body: "q".to_owned(),
            trivia: Some(Trivia::Choice {
                choices: vec!["a".to_owned(), "b".to_owned()],
                answer: 0,
            }),
        },
        Slot::Zayden,
        BY,
    )
    .await;
    assert!(matches!(unexpected, Err(PartyError::UnexpectedTrivia)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn open_trivia_round_trips(pool: PgPool) {
    let new = NewPrompt {
        body: "Capital of France?".to_owned(),
        trivia: Some(Trivia::Open {
            accepted: vec![
                " Paris ".to_owned(),
                String::new(),
                "paris fr".to_owned(),
            ],
        }),
    };
    deck::add(&pool, 1, Rating::Teen, PromptKind::Trivia, new, Slot::Zayden, BY)
        .await
        .unwrap();

    let entries =
        deck::list(&pool, 1, Rating::Teen, PromptKind::Trivia).await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].prompt.trivia,
        Some(Trivia::Open {
            accepted: vec!["Paris".to_owned(), "paris fr".to_owned()],
        })
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn trivia_prompt_with_choices_and_accepted_violates_check(pool: PgPool) {
    sqlx::query!("INSERT INTO guilds (id) VALUES (1)").execute(&pool).await.unwrap();

    let result = sqlx::query!(
        "INSERT INTO party_prompts
            (guild_id, kind, rating, body, choices, answer, accepted, author_id, review)
        VALUES (1, 'trivia', 'teen', 'q', ARRAY['a', 'b'], 0, ARRAY['a'], 9, 'pending')"
    )
    .execute(&pool)
    .await;

    let error = result.unwrap_err();
    assert_eq!(
        error.as_database_error().and_then(|error| error.constraint()),
        Some("party_prompts_trivia_format_check")
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn replace_twice_keeps_one_row(pool: PgPool) {
    let ids = globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();
    deck::replace(
        &pool,
        1,
        Rating::Teen,
        ids[0],
        new_prompt("first"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();
    deck::replace(
        &pool,
        1,
        Rating::Teen,
        ids[0],
        new_prompt("second"),
        Slot::Zayden,
        BY,
    )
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
    let wrong_rating = deck::replace(
        &pool,
        1,
        Rating::Teen,
        ids[0],
        new_prompt("x"),
        Slot::Zayden,
        BY,
    )
    .await;
    assert!(matches!(wrong_rating, Err(PartyError::NotFound)));

    let custom =
        deck::add(&pool, 1, Rating::Teen, KIND, new_prompt("c"), Slot::Zayden, BY)
            .await
            .unwrap();
    let guild_row = deck::replace(
        &pool,
        1,
        Rating::Teen,
        custom.id,
        new_prompt("x"),
        Slot::Zayden,
        BY,
    )
    .await;
    assert!(matches!(guild_row, Err(PartyError::NotFound)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn hidden_round_trips(pool: PgPool) {
    let ids = globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();

    deck::set_hidden(&pool, 1, Rating::Teen, ids[0], true, Slot::Zayden, BY)
        .await
        .unwrap();
    let entries = deck::list(&pool, 1, Rating::Teen, KIND).await.unwrap();
    assert!(entries[0].hidden);

    deck::set_hidden(&pool, 1, Rating::Teen, ids[0], false, Slot::Zayden, BY)
        .await
        .unwrap();
    let entries = deck::list(&pool, 1, Rating::Teen, KIND).await.unwrap();
    assert!(!entries[0].hidden);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_active_rejects_globals(pool: PgPool) {
    let ids = globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();
    let result =
        deck::set_active(&pool, 1, Rating::Teen, ids[0], false, Slot::Zayden, BY)
            .await;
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
    deck::set_hidden(&pool, 1, Rating::Teen, ids[0], true, Slot::Zayden, BY)
        .await
        .unwrap();
    let replacement = deck::replace(
        &pool,
        1,
        Rating::Teen,
        ids[1],
        new_prompt("mine"),
        Slot::Zayden,
        BY,
    )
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
