use jiff::Timestamp;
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
    pub created_at: Timestamp,
    pub revision: String,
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
            id, kind, rating, body, choices, answer, accepted,
            guild_id AS "guild_id!",
            author_id,
            replaces_id,
            created_at AS "created_at: jiff_sqlx::Timestamp",
            encode(sha256(convert_to(jsonb_build_array(body, choices, answer, accepted)::text, 'UTF8')), 'hex') AS "revision!"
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
                    r.accepted,
                )?,
                guild_id: r.guild_id,
                author_id: r.author_id,
                replaces_id: r.replaces_id,
                created_at: r.created_at.to_jiff(),
                revision: r.revision,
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

pub async fn promote(pool: &PgPool, id: i64, revision: &str) -> Result<Prompt> {
    let mut tx = pool.begin().await?;

    let current = sqlx::query!(
        r#"SELECT id, promoted_id,
            encode(sha256(convert_to(jsonb_build_array(body, choices, answer, accepted)::text, 'UTF8')), 'hex') AS "revision!"
        FROM party_prompts
        WHERE id = $1 AND guild_id IS NOT NULL AND review = 'pending'
        FOR UPDATE"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(PartyError::NotFound)?;

    if current.revision != revision {
        return Err(PartyError::Changed);
    }

    let existing_global = match current.promoted_id {
        Some(global_id) => {
            sqlx::query_scalar!(
                "SELECT id FROM party_prompts
                WHERE id = $1 AND guild_id IS NULL
                FOR UPDATE",
                global_id
            )
            .fetch_optional(&mut *tx)
            .await?
        },
        None => None,
    };

    let promoted = if let Some(global_id) = existing_global {
        let row = sqlx::query!(
            "UPDATE party_prompts g
            SET body = p.body, choices = p.choices, answer = p.answer,
                accepted = p.accepted, active = TRUE
            FROM party_prompts p
            WHERE p.id = $1 AND g.id = $2
            RETURNING g.id, g.kind, g.rating, g.body, g.choices, g.answer, g.accepted",
            id,
            global_id
        )
        .fetch_one(&mut *tx)
        .await?;
        prompt::from_row(
            row.id,
            &row.kind,
            &row.rating,
            row.body,
            row.choices,
            row.answer,
            row.accepted,
        )?
    } else {
        let row = sqlx::query!(
            "INSERT INTO party_prompts (kind, rating, body, choices, answer, accepted, author_id, review)
            SELECT kind, rating, body, choices, answer, accepted, author_id, 'none'
            FROM party_prompts WHERE id = $1
            RETURNING id, kind, rating, body, choices, answer, accepted",
            id
        )
        .fetch_one(&mut *tx)
        .await?;
        prompt::from_row(
            row.id,
            &row.kind,
            &row.rating,
            row.body,
            row.choices,
            row.answer,
            row.accepted,
        )?
    };

    sqlx::query!(
        "UPDATE party_prompts SET review = 'promoted', promoted_id = $2 WHERE id = $1",
        id,
        promoted.id
    )
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(promoted)
}

pub async fn reject(pool: &PgPool, id: i64, revision: &str) -> Result<()> {
    let mut tx = pool.begin().await?;

    let current = sqlx::query_scalar!(
        r#"SELECT encode(sha256(convert_to(jsonb_build_array(body, choices, answer, accepted)::text, 'UTF8')), 'hex') AS "revision!"
        FROM party_prompts
        WHERE id = $1 AND review = 'pending' AND guild_id IS NOT NULL
        FOR UPDATE"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(PartyError::NotFound)?;

    if current != revision {
        return Err(PartyError::Changed);
    }

    sqlx::query!(
        "UPDATE party_prompts SET review = 'rejected'
        WHERE id = $1 AND review = 'pending' AND guild_id IS NOT NULL",
        id
    )
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}
