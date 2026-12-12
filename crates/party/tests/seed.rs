use party::seed::{self, SeedRow};
use party::{PromptKind, Rating, deck};
use sqlx::PgPool;

fn row(key: &str, body: &str) -> SeedRow {
    SeedRow {
        seed_key: format!("teen:truth:{key}"),
        rating: Rating::Teen,
        kind: PromptKind::Truth,
        body: body.to_owned(),
        trivia: None,
    }
}

async fn drawn(pool: &PgPool) -> party::Result<Option<String>> {
    let prompt =
        deck::draw(pool, None, Rating::Teen, PromptKind::Truth, &[]).await?;
    Ok(prompt.map(|prompt| prompt.body))
}

#[test]
fn shipped_files_parse() {
    seed::parse_all().unwrap();
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn apply_is_idempotent(pool: PgPool) {
    let rows = [row("a", "one"), row("b", "two")];
    assert_eq!(seed::apply(&pool, &rows).await.unwrap().upserted, 2);
    assert_eq!(seed::apply(&pool, &rows).await.unwrap().upserted, 0);

    let changed = [row("a", "uno"), row("b", "two")];
    assert_eq!(seed::apply(&pool, &changed).await.unwrap().upserted, 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn removed_rows_retire_and_reactivate(pool: PgPool) {
    seed::apply(&pool, &[row("a", "one"), row("b", "two")]).await.unwrap();

    let report = seed::apply(&pool, &[row("a", "one")]).await.unwrap();
    assert_eq!(report.retired, 1);
    for _ in 0..10 {
        assert_eq!(drawn(&pool).await.unwrap().as_deref(), Some("one"));
    }

    let report =
        seed::apply(&pool, &[row("a", "one"), row("b", "two")]).await.unwrap();
    assert_eq!(report.upserted, 1);
    assert_eq!(report.retired, 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn trivia_rows_round_trip(pool: PgPool) {
    let trivia = party::Trivia::Choice {
        choices: vec!["a".to_owned(), "b".to_owned()],
        answer: 1,
    };
    let rows = [SeedRow {
        seed_key: "teen:trivia:q".to_owned(),
        rating: Rating::Teen,
        kind: PromptKind::Trivia,
        body: "q".to_owned(),
        trivia: Some(trivia.clone()),
    }];
    seed::apply(&pool, &rows).await.unwrap();

    let prompt = deck::draw(&pool, None, Rating::Teen, PromptKind::Trivia, &[])
        .await
        .unwrap()
        .unwrap();
    assert_eq!(prompt.trivia, Some(trivia));
}
