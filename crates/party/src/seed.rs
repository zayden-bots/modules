use std::collections::HashSet;

use serde::Deserialize;
use sqlx::PgPool;

use crate::error::{PartyError, Result};
use crate::kind::PromptKind;
use crate::prompt::{NewPrompt, Trivia};
use crate::rating::Rating;

pub struct SeedFile {
    pub rating: Rating,
    pub kind: PromptKind,
    pub path: &'static str,
    pub json: &'static str,
}

macro_rules! seed_file {
    ($rating:ident, $dir:literal, $kind:ident, $name:literal) => {
        SeedFile {
            rating: Rating::$rating,
            kind: PromptKind::$kind,
            path: concat!($dir, "/", $name, ".json"),
            json: include_str!(concat!("../seed/", $dir, "/", $name, ".json")),
        }
    };
}

macro_rules! seed_files {
    ($(($kind:ident, $name:literal)),* $(,)?) => {
        pub const FILES: &[SeedFile] = &[
            $(
                seed_file!(Teen, "teen", $kind, $name),
                seed_file!(Adult, "adult", $kind, $name),
            )*
        ];
    };
}

seed_files![
    (Truth, "truth"),
    (Dare, "dare"),
    (Nhie, "nhie"),
    (Wyr, "wyr"),
    (MostLikely, "most_likely"),
    (Spin, "spin"),
    (Trivia, "trivia"),
    (Qotd, "qotd"),
    (EightBall, "eight_ball"),
    (Joke, "joke"),
    (Boredom, "boredom"),
    (Fortune, "fortune"),
    (ShipLine, "ship_line"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedRow {
    pub seed_key: String,
    pub rating: Rating,
    pub kind: PromptKind,
    pub body: String,
    pub trivia: Option<Trivia>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedReport {
    pub upserted: u64,
    pub retired: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRow {
    key: String,
    body: String,
    choices: Option<Vec<String>>,
    answer: Option<usize>,
}

fn valid_key(key: &str) -> bool {
    (1..=40).contains(&key.len())
        && key.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
        })
}

pub fn parse_file(file: &SeedFile) -> Result<Vec<SeedRow>> {
    let fail =
        |reason: String| PartyError::Seed { file: file.path.to_owned(), reason };

    let raw: Vec<RawRow> =
        serde_json::from_str(file.json).map_err(|error| fail(error.to_string()))?;

    let mut seen = HashSet::new();
    let mut rows = Vec::with_capacity(raw.len());
    for row in raw {
        if !valid_key(&row.key) {
            return Err(fail(format!("invalid key {:?}", row.key)));
        }
        if !seen.insert(row.key.clone()) {
            return Err(fail(format!("duplicate key {:?}", row.key)));
        }

        let trivia = match (row.choices, row.answer) {
            (Some(choices), Some(answer)) => {
                Some(Trivia::Choice { choices, answer })
            },
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => {
                return Err(fail(format!(
                    "{}: choices and answer must appear together",
                    row.key
                )));
            },
        };

        let new = NewPrompt { body: row.body, trivia }
            .validated(file.kind)
            .map_err(|error| fail(format!("{}: {error}", row.key)))?;

        rows.push(SeedRow {
            seed_key: format!("{}:{}:{}", file.rating, file.kind, row.key),
            rating: file.rating,
            kind: file.kind,
            body: new.body,
            trivia: new.trivia,
        });
    }

    Ok(rows)
}

pub fn parse_all() -> Result<Vec<SeedRow>> {
    let mut rows = Vec::new();
    for file in FILES {
        rows.extend(parse_file(file)?);
    }
    Ok(rows)
}

pub async fn apply(pool: &PgPool, rows: &[SeedRow]) -> Result<SeedReport> {
    let payload = serde_json::Value::Array(
        rows.iter()
            .map(|row| {
                let (choices, answer) = match &row.trivia {
                    Some(Trivia::Choice { choices, answer }) => {
                        (Some(choices), Some(*answer))
                    },
                    _ => (None, None),
                };
                serde_json::json!({
                    "seed_key": row.seed_key,
                    "kind": row.kind.as_str(),
                    "rating": row.rating.as_str(),
                    "body": row.body,
                    "choices": choices,
                    "answer": answer,
                })
            })
            .collect(),
    );
    let keys: Vec<String> = rows.iter().map(|row| row.seed_key.clone()).collect();

    let mut tx = pool.begin().await?;

    let upserted = sqlx::query!(
        "INSERT INTO party_prompts (seed_key, kind, rating, body, choices, answer)
        SELECT s.seed_key, s.kind, s.rating, s.body, s.choices, s.answer
        FROM jsonb_to_recordset($1::jsonb) AS s(seed_key text, kind text, rating text, body text, choices text[], answer smallint)
        ON CONFLICT (seed_key) DO UPDATE
        SET kind = EXCLUDED.kind, rating = EXCLUDED.rating, body = EXCLUDED.body,
            choices = EXCLUDED.choices, answer = EXCLUDED.answer, accepted = NULL, active = TRUE
        WHERE (party_prompts.kind, party_prompts.rating, party_prompts.body, party_prompts.choices, party_prompts.answer, party_prompts.accepted, party_prompts.active)
              IS DISTINCT FROM (EXCLUDED.kind, EXCLUDED.rating, EXCLUDED.body, EXCLUDED.choices, EXCLUDED.answer, NULL::text[], TRUE)",
        payload
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();

    let retired = sqlx::query!(
        "UPDATE party_prompts SET active = FALSE
        WHERE seed_key IS NOT NULL AND active AND seed_key <> ALL($1::text[])",
        &keys
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();

    tx.commit().await?;
    Ok(SeedReport { upserted, retired })
}

pub async fn run(pool: &PgPool) -> Result<SeedReport> {
    apply(pool, &parse_all()?).await
}
