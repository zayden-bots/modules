mod common;

use common::{globals, new_prompt};
use party::{PromptKind, Rating, deck, review};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

const KIND: PromptKind = PromptKind::Truth;

async fn body(
    pool: &PgPool,
    guild: Option<i64>,
    rating: Rating,
    exclude: &[i64],
) -> party::Result<Option<String>> {
    let prompt = deck::draw(pool, guild, rating, KIND, exclude).await?;
    Ok(prompt.map(|prompt| prompt.body))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn ratings_are_separate(pool: PgPool) {
    globals(&pool, &[(Rating::Teen, KIND, "teen"), (Rating::Adult, KIND, "adult")])
        .await
        .unwrap();

    let teen = body(&pool, None, Rating::Teen, &[]).await.unwrap();
    assert_eq!(teen.as_deref(), Some("teen"));
    let adult = body(&pool, None, Rating::Adult, &[]).await.unwrap();
    assert_eq!(adult.as_deref(), Some("adult"));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn no_guild_draws_only_globals(pool: PgPool) {
    globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();
    deck::add(&pool, 1, Rating::Teen, KIND, new_prompt("custom"), Slot::Zayden, BY)
        .await
        .unwrap();

    for _ in 0..10 {
        let drawn = body(&pool, None, Rating::Teen, &[]).await.unwrap();
        assert_eq!(drawn.as_deref(), Some("global"));
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn hidden_global_is_per_guild(pool: PgPool) {
    let ids = globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();
    deck::set_hidden(&pool, 1, Rating::Teen, ids[0], true, Slot::Zayden, BY)
        .await
        .unwrap();

    assert_eq!(body(&pool, Some(1), Rating::Teen, &[]).await.unwrap(), None);
    let other = body(&pool, Some(2), Rating::Teen, &[]).await.unwrap();
    assert_eq!(other.as_deref(), Some("global"));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn replaced_global_draws_replacement(pool: PgPool) {
    let ids = globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();
    deck::replace(
        &pool,
        1,
        Rating::Teen,
        ids[0],
        new_prompt("mine"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();

    for _ in 0..5 {
        let drawn = body(&pool, Some(1), Rating::Teen, &[]).await.unwrap();
        assert_eq!(drawn.as_deref(), Some("mine"));
    }
    let other = body(&pool, Some(2), Rating::Teen, &[]).await.unwrap();
    assert_eq!(other.as_deref(), Some("global"));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn custom_row_is_not_shared(pool: PgPool) {
    deck::add(&pool, 1, Rating::Teen, KIND, new_prompt("custom"), Slot::Zayden, BY)
        .await
        .unwrap();

    let own = body(&pool, Some(1), Rating::Teen, &[]).await.unwrap();
    assert_eq!(own.as_deref(), Some("custom"));
    assert_eq!(body(&pool, Some(2), Rating::Teen, &[]).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn inactive_row_is_not_drawn(pool: PgPool) {
    let prompt = deck::add(
        &pool,
        1,
        Rating::Teen,
        KIND,
        new_prompt("custom"),
        Slot::Zayden,
        BY,
    )
    .await
    .unwrap();
    deck::set_active(&pool, 1, Rating::Teen, prompt.id, false, Slot::Zayden, BY)
        .await
        .unwrap();

    assert_eq!(body(&pool, Some(1), Rating::Teen, &[]).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn exclude_is_honoured_with_fallback(pool: PgPool) {
    let ids =
        globals(&pool, &[(Rating::Teen, KIND, "one"), (Rating::Teen, KIND, "two")])
            .await
            .unwrap();

    for _ in 0..10 {
        let drawn = body(&pool, None, Rating::Teen, &ids[..1]).await.unwrap();
        assert_eq!(drawn.as_deref(), Some("two"));
    }
    assert!(body(&pool, None, Rating::Teen, &ids).await.unwrap().is_some());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn promoted_row_is_not_drawn_twice_by_its_guild(pool: PgPool) {
    let own = deck::add(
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
    let revision = review::pending(&pool, None, None, 10, 0)
        .await
        .unwrap()
        .into_iter()
        .find(|item| item.prompt.id == own.id)
        .unwrap()
        .revision;
    let global = review::promote(&pool, own.id, &revision).await.unwrap();

    for _ in 0..10 {
        let drawn = deck::draw(&pool, Some(1), Rating::Teen, KIND, &[own.id])
            .await
            .unwrap()
            .unwrap();
        assert_eq!(drawn.id, own.id);
    }
    let other = deck::draw(&pool, Some(2), Rating::Teen, KIND, &[]).await.unwrap();
    assert_eq!(other.map(|prompt| prompt.id), Some(global.id));

    deck::set_active(&pool, 1, Rating::Teen, own.id, false, Slot::Zayden, BY)
        .await
        .unwrap();
    let after = deck::draw(&pool, Some(1), Rating::Teen, KIND, &[]).await.unwrap();
    assert_eq!(after.map(|prompt| prompt.id), Some(global.id));
}
