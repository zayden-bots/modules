use party::deck::{self, Review};
use party::{NewPrompt, PartyError, PromptKind, Rating, review};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

const KIND: PromptKind = PromptKind::Truth;

fn new_prompt(body: &str) -> NewPrompt {
    NewPrompt { body: body.to_owned(), trivia: None }
}

async fn revision_of(pool: &PgPool, id: i64) -> party::Result<String> {
    review::pending(pool, None, None, 100, 0)
        .await?
        .into_iter()
        .find(|item| item.prompt.id == id)
        .map(|item| item.revision)
        .ok_or(PartyError::NotFound)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn promote_copies_to_global(pool: PgPool) {
    let custom = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        new_prompt("shared"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();

    let revision = revision_of(&pool, custom.id).await.unwrap();
    let promoted = review::promote(&pool, custom.id, &revision).await.unwrap();
    assert_ne!(promoted.id, custom.id);
    assert_eq!(promoted.body, "shared");

    let row = sqlx::query!(
        "SELECT guild_id, review, promoted_id FROM party_prompts WHERE id = $1",
        promoted.id
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row.guild_id, None);
    assert_eq!(row.review, Review::None.as_str());

    let original = sqlx::query!(
        "SELECT review, promoted_id FROM party_prompts WHERE id = $1",
        custom.id
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(original.review, Review::Promoted.as_str());
    assert_eq!(original.promoted_id, Some(promoted.id));

    let drawn = deck::draw(&pool, Some(2), Rating::Teen, KIND, &[]).await.unwrap();
    assert_eq!(drawn.map(|prompt| prompt.body).as_deref(), Some("shared"));

    let again = review::promote(&pool, custom.id, &revision).await;
    assert!(matches!(again, Err(PartyError::NotFound)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn reject_marks_rejected(pool: PgPool) {
    let custom =
        deck::add(&pool, 1, Rating::Teen, KIND, new_prompt("no"), Slot::Zayden, BY)
            .await
            .unwrap();
    let revision = revision_of(&pool, custom.id).await.unwrap();
    review::reject(&pool, custom.id, &revision).await.unwrap();

    let entries = deck::list(&pool, 1, Rating::Teen, KIND).await.unwrap();
    assert_eq!(entries[0].review, Review::Rejected);

    let again = review::reject(&pool, custom.id, &revision).await;
    assert!(matches!(again, Err(PartyError::NotFound)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn promote_with_stale_revision_is_changed(pool: PgPool) {
    let custom = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        new_prompt("before"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();
    let revision = revision_of(&pool, custom.id).await.unwrap();
    deck::update(
        &pool,
        1,
        Rating::Teen,
        custom.id,
        new_prompt("after"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();

    let result = review::promote(&pool, custom.id, &revision).await;
    assert!(matches!(result, Err(PartyError::Changed)));

    let globals = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM party_prompts WHERE guild_id IS NULL"#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(globals, 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn reject_with_stale_revision_is_changed(pool: PgPool) {
    let custom = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        new_prompt("before"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();
    let revision = revision_of(&pool, custom.id).await.unwrap();
    deck::update(
        &pool,
        1,
        Rating::Teen,
        custom.id,
        new_prompt("after"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();

    let result = review::reject(&pool, custom.id, &revision).await;
    assert!(matches!(result, Err(PartyError::Changed)));

    let entries = deck::list(&pool, 1, Rating::Teen, KIND).await.unwrap();
    assert_eq!(entries[0].review, Review::Pending);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pending_filters_by_rating(pool: PgPool) {
    deck::add(&pool, 1, Rating::Teen, KIND, new_prompt("teen"), Slot::Zayden, BY)
        .await
        .unwrap();
    deck::add(&pool, 1, Rating::Adult, KIND, new_prompt("adult"), Slot::Zayden, BY)
        .await
        .unwrap();

    let teen =
        review::pending(&pool, Some(Rating::Teen), None, 10, 0).await.unwrap();
    assert_eq!(teen.len(), 1);
    assert_eq!(teen[0].prompt.body, "teen");
    assert_eq!(teen[0].guild_id, 1);
    assert_eq!(teen[0].author_id, Some(5));

    let all = review::pending(&pool, None, None, 10, 0).await.unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(review::pending_count(&pool, None, None).await.unwrap(), 2);
    assert_eq!(
        review::pending_count(&pool, Some(Rating::Adult), Some(KIND)).await.unwrap(),
        1
    );
}
