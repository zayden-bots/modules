use sqlx::PgPool;

use crate::error::{PartyError, Result};
use crate::kind::PromptKind;
use crate::prompt::{self, Prompt};
use crate::rating::Rating;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingPrompt {
    pub prompt: Prompt,
    pub guild_id: i64,
    pub author_id: Option<i64>,
    pub replaces_id: Option<i64>,
    pub created_at: jiff::Timestamp,
}

pub async fn pending(
    pool: &PgPool,
    rating: Option<Rating>,
    kind: Option<PromptKind>,
    limit: i64,
    offset: i64,
) -> Result<Vec<PendingPrompt>> {
    let rows = sqlx::query!(
        r#"SELECT
            id, kind, rating, body, choices, answer,
            guild_id AS "guild_id!",
            author_id,
            replaces_id,
            created_at AS "created_at: jiff_sqlx::Timestamp"
        FROM party_prompts
        WHERE review = 'pending' AND active AND guild_id IS NOT NULL
          AND ($1::text IS NULL OR rating = $1)
          AND ($2::text IS NULL OR kind = $2)
        ORDER BY created_at, id
        LIMIT $3 OFFSET $4"#,
        rating.map(Rating::as_str),
        kind.map(PromptKind::as_str),
        limit,
        offset
    )
    .fetch_all(pool)
    .await?;

    rows.into_iter()
        .map(|r| {
            Ok(PendingPrompt {
                prompt: prompt::from_row(
                    r.id, &r.kind, &r.rating, r.body, r.choices, r.answer,
                )?,
                guild_id: r.guild_id,
                author_id: r.author_id,
                replaces_id: r.replaces_id,
                created_at: r.created_at.to_jiff(),
            })
        })
        .collect()
}

pub async fn pending_count(
    pool: &PgPool,
    rating: Option<Rating>,
    kind: Option<PromptKind>,
) -> Result<i64> {
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
        FROM party_prompts
        WHERE review = 'pending' AND active AND guild_id IS NOT NULL
          AND ($1::text IS NULL OR rating = $1)
          AND ($2::text IS NULL OR kind = $2)"#,
        rating.map(Rating::as_str),
        kind.map(PromptKind::as_str)
    )
    .fetch_one(pool)
    .await?;

    Ok(count)
}

pub async fn promote(pool: &PgPool, id: i64) -> Result<Prompt> {
    let mut tx = pool.begin().await?;

    sqlx::query_scalar!(
        "SELECT id FROM party_prompts
        WHERE id = $1 AND guild_id IS NOT NULL AND review = 'pending'
        FOR UPDATE",
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(PartyError::NotFound)?;

    let row = sqlx::query!(
        "INSERT INTO party_prompts (kind, rating, body, choices, answer, author_id, review)
        SELECT kind, rating, body, choices, answer, author_id, 'none'
        FROM party_prompts WHERE id = $1
        RETURNING id, kind, rating, body, choices, answer",
        id
    )
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query!(
        "UPDATE party_prompts SET review = 'promoted', promoted_id = $2 WHERE id = $1",
        id,
        row.id
    )
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    prompt::from_row(
        row.id,
        &row.kind,
        &row.rating,
        row.body,
        row.choices,
        row.answer,
    )
}

pub async fn reject(pool: &PgPool, id: i64) -> Result<()> {
    let result = sqlx::query!(
        "UPDATE party_prompts SET review = 'rejected'
        WHERE id = $1 AND review = 'pending' AND guild_id IS NOT NULL",
        id
    )
    .execute(pool)
    .await?;

    if result.rows_affected() == 0 {
        return Err(PartyError::NotFound);
    }
    Ok(())
}
