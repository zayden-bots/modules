mod common;

use common::{globals, new_prompt};
use party::deck::Review;
use party::{PartyError, PromptKind, Rating, deck, review};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

const KIND: PromptKind = PromptKind::Truth;

async fn revision_of(pool: &PgPool, id: i64) -> party::Result<String> {
    review::pending(pool, None, None, 100, 0)
        .await?
        .into_iter()
        .find(|item| item.prompt.id == id)
        .map(|item| item.revision)
        .ok_or(PartyError::NotFound)
}

async fn review_of(
    pool: &PgPool,
    guild: i64,
    id: i64,
) -> party::Result<Option<Review>> {
    let entries = deck::list(pool, guild, Rating::Teen, KIND).await?;
    Ok(entries.iter().find(|entry| entry.prompt.id == id).map(|entry| entry.review))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn update_edits_in_place_and_returns_to_review(pool: PgPool) {
    let added =
        deck::add(&pool, 1, Rating::Teen, KIND, new_prompt("old"), Slot::Zayden, BY)
            .await
            .unwrap();
    let revision = revision_of(&pool, added.id).await.unwrap();
    review::promote(&pool, added.id, &revision).await.unwrap();
    let after_promote = review_of(&pool, 1, added.id).await.unwrap();
    assert_eq!(after_promote, Some(Review::Promoted));

    let updated = deck::update(
        &pool,
        1,
        Rating::Teen,
        added.id,
        new_prompt("new"),
        Slot::Zayden,
        Editor { user: 10, ..BY },
    )
    .await
    .unwrap();
    assert_eq!(updated.id, added.id);
    assert_eq!(updated.body, "new");
    let after_update = review_of(&pool, 1, added.id).await.unwrap();
    assert_eq!(after_update, Some(Review::Pending));

    let pending = review::pending(&pool, None, None, 10, 0).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].prompt.id, added.id);
    assert_eq!(pending[0].author_id, Some(10));

    let promoted = sqlx::query_scalar!(
        "SELECT promoted_id FROM party_prompts WHERE id = $1",
        added.id
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(promoted.is_some());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn repromoting_an_edited_prompt_updates_the_global_copy(pool: PgPool) {
    let added =
        deck::add(&pool, 1, Rating::Teen, KIND, new_prompt("old"), Slot::Zayden, BY)
            .await
            .unwrap();
    let revision = revision_of(&pool, added.id).await.unwrap();
    let first = review::promote(&pool, added.id, &revision).await.unwrap();

    deck::update(
        &pool,
        1,
        Rating::Teen,
        added.id,
        new_prompt("new"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();
    let revision = revision_of(&pool, added.id).await.unwrap();
    let second = review::promote(&pool, added.id, &revision).await.unwrap();

    assert_eq!(second.id, first.id);
    assert_eq!(second.body, "new");
    let rows =
        sqlx::query_scalar!("SELECT body FROM party_prompts WHERE guild_id IS NULL")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows, vec!["new".to_owned()]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_is_capped_per_guild_and_rating(pool: PgPool) {
    deck::add(&pool, 1, Rating::Teen, KIND, new_prompt("seed"), Slot::Zayden, BY)
        .await
        .unwrap();
    sqlx::query!(
        "INSERT INTO party_prompts (guild_id, kind, rating, body, author_id, review)
        SELECT 1, 'truth', 'teen', 'filler ' || n, 9, 'pending'
        FROM generate_series(1, $1::int) AS n",
        i32::try_from(deck::MAX_GUILD_PROMPTS - 1).unwrap()
    )
    .execute(&pool)
    .await
    .unwrap();

    let full = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        new_prompt("one more"),
        Slot::Zayden,
        BY,
    )
    .await;
    assert!(matches!(full, Err(PartyError::DeckFull)));

    deck::add(&pool, 1, Rating::Adult, KIND, new_prompt("adult"), Slot::Zayden, BY)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn update_rejects_global_wrong_rating_and_other_guild(pool: PgPool) {
    let ids = globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();
    let mine = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        new_prompt("mine"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();

    let global = deck::update(
        &pool,
        1,
        Rating::Teen,
        ids[0],
        new_prompt("x"),
        Slot::Zayden,
        BY,
    )
    .await;
    assert!(matches!(global, Err(PartyError::NotFound)));

    let rating = deck::update(
        &pool,
        1,
        Rating::Adult,
        mine.id,
        new_prompt("x"),
        Slot::Zayden,
        BY,
    )
    .await;
    assert!(matches!(rating, Err(PartyError::NotFound)));

    let other = deck::update(
        &pool,
        2,
        Rating::Teen,
        mine.id,
        new_prompt("x"),
        Slot::Zayden,
        BY,
    )
    .await;
    assert!(matches!(other, Err(PartyError::NotFound)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn update_validates_body(pool: PgPool) {
    let mine = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        new_prompt("mine"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();

    let long = "a".repeat(501);
    let result = deck::update(
        &pool,
        1,
        Rating::Teen,
        mine.id,
        new_prompt(&long),
        Slot::Zayden,
        BY,
    )
    .await;
    assert!(matches!(result, Err(PartyError::InvalidBody)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_active_with_wrong_rating_is_not_found(pool: PgPool) {
    let mine = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        new_prompt("mine"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();

    let result =
        deck::set_active(&pool, 1, Rating::Adult, mine.id, false, Slot::Zayden, BY)
            .await;
    assert!(matches!(result, Err(PartyError::NotFound)));
    deck::set_active(&pool, 1, Rating::Teen, mine.id, false, Slot::Zayden, BY)
        .await
        .unwrap();
}
