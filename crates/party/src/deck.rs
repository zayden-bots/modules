use std::str::FromStr;

use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::config::{Area, added, edited};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;

use crate::error::{PartyError, Result};
use crate::kind::PromptKind;
use crate::prompt::{self, NewPrompt, Prompt};
use crate::rating::Rating;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    None,
    Pending,
    Promoted,
    Rejected,
}

impl Review {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Pending => "pending",
            Self::Promoted => "promoted",
            Self::Rejected => "rejected",
        }
    }
}

impl FromStr for Review {
    type Err = PartyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        [Self::None, Self::Pending, Self::Promoted, Self::Rejected]
            .into_iter()
            .find(|review| review.as_str() == s)
            .ok_or_else(|| PartyError::UnknownValue {
                field: "review",
                value: s.to_owned(),
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Global,
    Custom,
    Replacement { replaces: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckEntry {
    pub prompt: Prompt,
    pub source: Source,
    pub active: bool,
    pub review: Review,
    pub hidden: bool,
    pub replaced_by: Option<i64>,
}

pub async fn draw(
    pool: &PgPool,
    guild_id: Option<i64>,
    rating: Rating,
    kind: PromptKind,
    exclude: &[i64],
) -> Result<Option<Prompt>> {
    if let Some(prompt) = draw_once(pool, guild_id, rating, kind, exclude).await? {
        return Ok(Some(prompt));
    }
    if exclude.is_empty() {
        return Ok(None);
    }
    draw_once(pool, guild_id, rating, kind, &[]).await
}

async fn draw_once(
    pool: &PgPool,
    guild_id: Option<i64>,
    rating: Rating,
    kind: PromptKind,
    exclude: &[i64],
) -> Result<Option<Prompt>> {
    let row = sqlx::query!(
        r#"SELECT p.id, p.kind, p.rating, p.body, p.choices, p.answer, p.accepted
        FROM party_prompts p
        WHERE p.kind = $1 AND p.rating = $2 AND p.active AND p.id <> ALL($4::bigint[])
          AND (
            p.guild_id = $3
            OR (p.guild_id IS NULL
                AND NOT EXISTS (SELECT 1 FROM party_prompt_hidden h WHERE h.guild_id = $3 AND h.prompt_id = p.id)
                AND NOT EXISTS (SELECT 1 FROM party_prompts r WHERE r.guild_id = $3 AND r.replaces_id = p.id AND r.active)
                AND NOT EXISTS (SELECT 1 FROM party_prompts o WHERE o.guild_id = $3 AND o.promoted_id = p.id AND o.active))
          )
        ORDER BY random()
        LIMIT 1"#,
        kind.as_str(),
        rating.as_str(),
        guild_id,
        exclude
    )
    .fetch_optional(pool)
    .await?;

    row.map(|r| {
        prompt::from_row(
            r.id, &r.kind, &r.rating, r.body, r.choices, r.answer, r.accepted,
        )
    })
    .transpose()
}

pub const MAX_GUILD_PROMPTS: i64 = 500;

const fn area(slot: Slot) -> Area {
    Area::new("Party games").slot(slot)
}

fn named(kind: PromptKind, id: i64) -> String {
    format!("{} prompt `#{id}`", kind.label())
}

pub async fn add(
    pool: &PgPool,
    guild_id: i64,
    rating: Rating,
    kind: PromptKind,
    new: NewPrompt,
    slot: Slot,
    by: Editor,
) -> Result<Prompt> {
    let new = new.validated(kind)?;
    let columns = prompt::trivia_columns(new.trivia.as_ref())?;

    let area = area(slot);
    let mut tx = pool.begin().await?;
    area.lock(&mut tx, guild_id).await?;
    ensure_guild(&mut *tx, guild_id).await?;

    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM party_prompts WHERE guild_id = $1 AND rating = $2"#,
        guild_id,
        rating.as_str()
    )
    .fetch_one(&mut *tx)
    .await?;
    if count >= MAX_GUILD_PROMPTS {
        return Err(PartyError::DeckFull);
    }

    let row = sqlx::query!(
        "INSERT INTO party_prompts (guild_id, kind, rating, body, choices, answer, accepted, author_id, review)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'pending')
        RETURNING id, kind, rating, body, choices, answer, accepted",
        guild_id,
        kind.as_str(),
        rating.as_str(),
        new.body,
        columns.choices,
        columns.answer,
        columns.accepted,
        by.user
    )
    .fetch_one(&mut *tx)
    .await?;

    let line = added(named(kind, row.id));
    area.log(&mut tx, guild_id, by, &[line]).await?;
    tx.commit().await?;
    prompt::from_row(
        row.id,
        &row.kind,
        &row.rating,
        row.body,
        row.choices,
        row.answer,
        row.accepted,
    )
}

pub async fn replace(
    pool: &PgPool,
    guild_id: i64,
    rating: Rating,
    global_id: i64,
    new: NewPrompt,
    slot: Slot,
    by: Editor,
) -> Result<Prompt> {
    let kind: PromptKind = sqlx::query_scalar!(
        "SELECT kind FROM party_prompts
        WHERE id = $1 AND guild_id IS NULL AND rating = $2 AND active",
        global_id,
        rating.as_str()
    )
    .fetch_optional(pool)
    .await?
    .ok_or(PartyError::NotFound)?
    .parse()?;

    let new = new.validated(kind)?;
    let columns = prompt::trivia_columns(new.trivia.as_ref())?;

    let area = area(slot);
    let mut tx = pool.begin().await?;
    area.lock(&mut tx, guild_id).await?;
    let unchanged = sqlx::query_scalar!(
        r#"SELECT EXISTS(
            SELECT 1 FROM party_prompts
            WHERE guild_id = $1 AND replaces_id = $2 AND active AND body = $3
                AND choices IS NOT DISTINCT FROM $4::text[]
                AND answer IS NOT DISTINCT FROM $5::smallint
                AND accepted IS NOT DISTINCT FROM $6::text[]
        ) AS "unchanged!""#,
        guild_id,
        global_id,
        new.body,
        columns.choices,
        columns.answer,
        columns.accepted
    )
    .fetch_one(&mut *tx)
    .await?;
    ensure_guild(&mut *tx, guild_id).await?;

    let row = sqlx::query!(
        "INSERT INTO party_prompts (guild_id, replaces_id, kind, rating, body, choices, answer, accepted, author_id, review)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'pending')
        ON CONFLICT (guild_id, replaces_id) WHERE replaces_id IS NOT NULL
        DO UPDATE SET body = EXCLUDED.body, choices = EXCLUDED.choices,
            answer = EXCLUDED.answer, accepted = EXCLUDED.accepted,
            author_id = EXCLUDED.author_id,
            review = 'pending', promoted_id = NULL, active = TRUE
        RETURNING id, kind, rating, body, choices, answer, accepted",
        guild_id,
        global_id,
        kind.as_str(),
        rating.as_str(),
        new.body,
        columns.choices,
        columns.answer,
        columns.accepted,
        by.user
    )
    .fetch_one(&mut *tx)
    .await?;

    if !unchanged {
        let line = edited(format_args!(
            "{}, which replaces `#{global_id}`",
            named(kind, row.id)
        ));
        area.log(&mut tx, guild_id, by, &[line]).await?;
    }
    tx.commit().await?;
    prompt::from_row(
        row.id,
        &row.kind,
        &row.rating,
        row.body,
        row.choices,
        row.answer,
        row.accepted,
    )
}

pub async fn set_hidden(
    pool: &PgPool,
    guild_id: i64,
    rating: Rating,
    global_id: i64,
    hidden: bool,
    slot: Slot,
    by: Editor,
) -> Result<()> {
    let kind: PromptKind = sqlx::query_scalar!(
        "SELECT kind FROM party_prompts
        WHERE id = $1 AND guild_id IS NULL AND rating = $2",
        global_id,
        rating.as_str()
    )
    .fetch_optional(pool)
    .await?
    .ok_or(PartyError::NotFound)?
    .parse()?;

    let area = area(slot);
    let mut tx = pool.begin().await?;
    area.lock(&mut tx, guild_id).await?;
    let (result, label) = if hidden {
        ensure_guild(&mut *tx, guild_id).await?;
        let result = sqlx::query!(
            "INSERT INTO party_prompt_hidden (guild_id, prompt_id)
            VALUES ($1, $2) ON CONFLICT DO NOTHING",
            guild_id,
            global_id
        )
        .execute(&mut *tx)
        .await?;
        (result, "Hidden")
    } else {
        let result = sqlx::query!(
            "DELETE FROM party_prompt_hidden WHERE guild_id = $1 AND prompt_id = $2",
            guild_id,
            global_id
        )
        .execute(&mut *tx)
        .await?;
        (result, "Shown again")
    };

    if result.rows_affected() > 0 {
        let line = format!("**{label}:** {}", named(kind, global_id));
        area.log(&mut tx, guild_id, by, &[line]).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn update(
    pool: &PgPool,
    guild_id: i64,
    rating: Rating,
    prompt_id: i64,
    new: NewPrompt,
    slot: Slot,
    by: Editor,
) -> Result<Prompt> {
    let kind: PromptKind = sqlx::query_scalar!(
        "SELECT kind FROM party_prompts WHERE id = $1 AND guild_id = $2 AND rating = $3",
        prompt_id,
        guild_id,
        rating.as_str()
    )
    .fetch_optional(pool)
    .await?
    .ok_or(PartyError::NotFound)?
    .parse()?;

    let new = new.validated(kind)?;
    let columns = prompt::trivia_columns(new.trivia.as_ref())?;

    let area = area(slot);
    let mut tx = pool.begin().await?;
    area.lock(&mut tx, guild_id).await?;
    let unchanged = sqlx::query_scalar!(
        r#"SELECT EXISTS(
            SELECT 1 FROM party_prompts
            WHERE id = $1 AND guild_id = $2 AND body = $3
                AND choices IS NOT DISTINCT FROM $4::text[]
                AND answer IS NOT DISTINCT FROM $5::smallint
                AND accepted IS NOT DISTINCT FROM $6::text[]
        ) AS "unchanged!""#,
        prompt_id,
        guild_id,
        new.body,
        columns.choices,
        columns.answer,
        columns.accepted
    )
    .fetch_one(&mut *tx)
    .await?;

    let row = sqlx::query!(
        "UPDATE party_prompts
        SET body = $4, choices = $5, answer = $6, accepted = $7, author_id = $8,
            review = 'pending'
        WHERE id = $1 AND guild_id = $2 AND rating = $3
        RETURNING id, kind, rating, body, choices, answer, accepted",
        prompt_id,
        guild_id,
        rating.as_str(),
        new.body,
        columns.choices,
        columns.answer,
        columns.accepted,
        by.user
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(PartyError::NotFound)?;

    if !unchanged {
        let line = edited(named(kind, row.id));
        area.log(&mut tx, guild_id, by, &[line]).await?;
    }
    tx.commit().await?;
    prompt::from_row(
        row.id,
        &row.kind,
        &row.rating,
        row.body,
        row.choices,
        row.answer,
        row.accepted,
    )
}

pub async fn set_active(
    pool: &PgPool,
    guild_id: i64,
    rating: Rating,
    prompt_id: i64,
    active: bool,
    slot: Slot,
    by: Editor,
) -> Result<()> {
    let area = area(slot);
    let mut tx = pool.begin().await?;
    area.lock(&mut tx, guild_id).await?;
    let old = sqlx::query!(
        "SELECT kind, active FROM party_prompts
        WHERE id = $2 AND guild_id = $1 AND rating = $3",
        guild_id,
        prompt_id,
        rating.as_str()
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(PartyError::NotFound)?;

    sqlx::query!(
        "UPDATE party_prompts SET active = $4
        WHERE id = $2 AND guild_id = $1 AND rating = $3",
        guild_id,
        prompt_id,
        rating.as_str(),
        active
    )
    .execute(&mut *tx)
    .await?;

    if old.active != active {
        let label = if active { "Switched on" } else { "Switched off" };
        let line = format!("**{label}:** {}", named(old.kind.parse()?, prompt_id));
        area.log(&mut tx, guild_id, by, &[line]).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn list(
    pool: &PgPool,
    guild_id: i64,
    rating: Rating,
    kind: PromptKind,
) -> Result<Vec<DeckEntry>> {
    let rows = sqlx::query!(
        r#"SELECT
            p.id, p.kind, p.rating, p.body, p.choices, p.answer, p.accepted,
            p.replaces_id, p.active, p.review,
            p.guild_id IS NULL AS "global!",
            EXISTS (
                SELECT 1 FROM party_prompt_hidden h
                WHERE h.guild_id = $1 AND h.prompt_id = p.id
            ) AS "hidden!",
            (SELECT r.id FROM party_prompts r
             WHERE r.guild_id = $1 AND r.replaces_id = p.id) AS replaced_by
        FROM party_prompts p
        WHERE p.kind = $2 AND p.rating = $3
          AND ((p.guild_id IS NULL AND p.active) OR p.guild_id = $1)
        ORDER BY p.guild_id IS NOT NULL, p.id"#,
        guild_id,
        kind.as_str(),
        rating.as_str()
    )
    .fetch_all(pool)
    .await?;

    rows.into_iter()
        .map(|r| {
            let source = match (r.replaces_id, r.global) {
                (Some(replaces), _) => Source::Replacement { replaces },
                (None, true) => Source::Global,
                (None, false) => Source::Custom,
            };
            Ok(DeckEntry {
                prompt: prompt::from_row(
                    r.id, &r.kind, &r.rating, r.body, r.choices, r.answer,
                    r.accepted,
                )?,
                source,
                active: r.active,
                review: r.review.parse()?,
                hidden: r.hidden,
                replaced_by: r.replaced_by,
            })
        })
        .collect()
}
