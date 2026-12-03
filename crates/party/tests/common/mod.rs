use party::seed::{self, SeedRow};
use party::{PromptKind, Rating};
use sqlx::PgPool;

pub(crate) async fn globals(
    pool: &PgPool,
    rows: &[(Rating, PromptKind, &str)],
) -> party::Result<Vec<i64>> {
    let seed_rows: Vec<SeedRow> = rows
        .iter()
        .enumerate()
        .map(|(index, (rating, kind, body))| SeedRow {
            seed_key: format!("test:{index}"),
            rating: *rating,
            kind: *kind,
            body: (*body).to_owned(),
            trivia: None,
        })
        .collect();
    seed::apply(pool, &seed_rows).await?;

    let mut ids = Vec::new();
    for row in &seed_rows {
        let id = sqlx::query_scalar!(
            "SELECT id FROM party_prompts WHERE seed_key = $1",
            row.seed_key
        )
        .fetch_one(pool)
        .await?;
        ids.push(id);
    }
    Ok(ids)
}

pub(crate) fn new_prompt(body: &str) -> party::NewPrompt {
    party::NewPrompt { body: body.to_owned(), trivia: None }
}
