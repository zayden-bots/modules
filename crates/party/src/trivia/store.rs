use contracts::{Bump, activity};
use jiff::Timestamp;
use serenity::all::{GenericChannelId, GuildId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_core::{Capabilities, as_u64};

use super::{
    Answer,
    Grader,
    Question,
    Response,
    Round,
    Verdict,
    score,
    validate_reveal_secs,
};
use crate::board::TRIVIA_STAT;
use crate::error::{PartyError, Result, RoundError};
use crate::prompt::{self, Trivia};

struct RoundRow {
    id: i64,
    session_id: i64,
    guild_id: i64,
    application_id: i64,
    slot: String,
    channel_id: i64,
    host_id: i64,
    reveal_secs: i32,
    source: String,
    round_no: i32,
    prompt_id: Option<i64>,
    source_key: Option<String>,
    body: String,
    choices: Option<Vec<String>>,
    answer: Option<i16>,
    accepted: Option<Vec<String>>,
    message_id: Option<i64>,
    deadline: jiff_sqlx::Timestamp,
    revealed_at: Option<jiff_sqlx::Timestamp>,
}

fn parse_slot(slot: &str) -> Result<Slot> {
    slot.parse().map_err(|_unknown| PartyError::UnknownValue {
        field: "slot",
        value: slot.to_owned(),
    })
}

impl TryFrom<RoundRow> for Round {
    type Error = PartyError;

    fn try_from(row: RoundRow) -> Result<Self> {
        let format =
            prompt::trivia_from_columns(row.choices, row.answer, row.accepted)?
                .ok_or(PartyError::InvalidTrivia)?;
        Ok(Self {
            id: row.id,
            session_id: row.session_id,
            guild_id: row.guild_id,
            application_id: row.application_id,
            slot: parse_slot(&row.slot)?,
            channel_id: row.channel_id,
            host_id: row.host_id,
            reveal_secs: row.reveal_secs,
            source: row.source,
            round_no: row.round_no,
            question: Question {
                prompt_id: row.prompt_id,
                source_key: row.source_key,
                body: row.body,
                format,
            },
            message_id: row.message_id,
            deadline: row.deadline.to_jiff(),
            revealed_at: row.revealed_at.map(jiff_sqlx::Timestamp::to_jiff),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewSession<'a> {
    pub guild_id: i64,
    pub slot: Slot,
    pub application_id: i64,
    pub channel_id: i64,
    pub host_id: i64,
    pub reveal_secs: i32,
    /// The key of the source every later round draws from.
    pub source: &'a str,
}

pub async fn create_session(pool: &PgPool, new: NewSession<'_>) -> Result<i64> {
    validate_reveal_secs(new.reveal_secs)?;

    let mut tx = pool.begin().await?;
    ensure_guild(&mut *tx, new.guild_id).await?;

    let id = sqlx::query_scalar!(
        "INSERT INTO party_trivia_sessions
            (guild_id, slot, application_id, channel_id, host_id, reveal_secs, source)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        RETURNING id",
        new.guild_id,
        new.slot.as_str(),
        new.application_id,
        new.channel_id,
        new.host_id,
        new.reveal_secs,
        new.source
    )
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(id)
}

pub async fn start_round(
    pool: &PgPool,
    session_id: i64,
    round_no: i32,
    question: &Question,
    deadline: Timestamp,
) -> Result<Option<Round>> {
    let columns = prompt::trivia_columns(Some(&question.format))?;

    let id = sqlx::query_scalar!(
        "INSERT INTO party_trivia_rounds
            (session_id, round_no, prompt_id, source_key, body, choices, answer,
            accepted, deadline)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9::text::timestamptz)
        ON CONFLICT (session_id, round_no) DO NOTHING
        RETURNING id",
        session_id,
        round_no,
        question.prompt_id,
        question.source_key,
        question.body,
        columns.choices,
        columns.answer,
        columns.accepted,
        deadline.to_string()
    )
    .fetch_optional(pool)
    .await?;

    let Some(id) = id else {
        return Ok(None);
    };
    round(pool, id).await?.ok_or(PartyError::NotFound).map(Some)
}

pub async fn round(pool: &PgPool, round_id: i64) -> Result<Option<Round>> {
    sqlx::query_as!(
        RoundRow,
        r#"SELECT
            r.id, r.session_id, s.guild_id, s.application_id, s.slot, s.channel_id,
            s.host_id, s.reveal_secs, s.source, r.round_no, r.prompt_id,
            r.source_key, r.body, r.choices, r.answer, r.accepted, r.message_id,
            r.deadline AS "deadline: jiff_sqlx::Timestamp",
            r.revealed_at AS "revealed_at: jiff_sqlx::Timestamp"
        FROM party_trivia_rounds r
        JOIN party_trivia_sessions s ON s.id = r.session_id
        WHERE r.id = $1"#,
        round_id
    )
    .fetch_optional(pool)
    .await?
    .map(Round::try_from)
    .transpose()
}

pub async fn round_by_no(
    pool: &PgPool,
    session_id: i64,
    round_no: i32,
) -> Result<Option<Round>> {
    sqlx::query_as!(
        RoundRow,
        r#"SELECT
            r.id, r.session_id, s.guild_id, s.application_id, s.slot, s.channel_id,
            s.host_id, s.reveal_secs, s.source, r.round_no, r.prompt_id,
            r.source_key, r.body, r.choices, r.answer, r.accepted, r.message_id,
            r.deadline AS "deadline: jiff_sqlx::Timestamp",
            r.revealed_at AS "revealed_at: jiff_sqlx::Timestamp"
        FROM party_trivia_rounds r
        JOIN party_trivia_sessions s ON s.id = r.session_id
        WHERE r.session_id = $1 AND r.round_no = $2"#,
        session_id,
        round_no
    )
    .fetch_optional(pool)
    .await?
    .map(Round::try_from)
    .transpose()
}

/// Keys of sourced questions asked in a guild, newest first.
pub async fn recent_source_keys(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    limit: i64,
) -> Result<Vec<String>> {
    let keys = sqlx::query_scalar!(
        r#"SELECT r.source_key AS "source_key!"
        FROM party_trivia_rounds r
        JOIN party_trivia_sessions s ON s.id = r.session_id
        WHERE s.guild_id = $1 AND s.slot = $2 AND r.source_key IS NOT NULL
        ORDER BY r.id DESC
        LIMIT $3"#,
        guild_id,
        slot.as_str(),
        limit
    )
    .fetch_all(pool)
    .await?;
    Ok(keys)
}

pub async fn set_message(
    pool: &PgPool,
    round_id: i64,
    message_id: i64,
) -> Result<()> {
    sqlx::query!(
        "UPDATE party_trivia_rounds SET message_id = $2 WHERE id = $1",
        round_id,
        message_id
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn answer(
    pool: &PgPool,
    round: &Round,
    user_id: i64,
    response: &Response,
    now: Timestamp,
) -> Result<()> {
    if !round.is_open(now) {
        return Err(RoundError::Ended.into());
    }
    if round.question.is_one_off() && round.host_id == user_id {
        return Err(RoundError::HostCannotAnswer.into());
    }

    let (choice, text) = match (response, &round.question.format) {
        (Response::Choice(index), Trivia::Choice { choices, .. })
            if *index < choices.len() =>
        {
            let choice =
                i16::try_from(*index).ok().ok_or(RoundError::InvalidChoice)?;
            (Some(choice), None)
        },
        (Response::Text(text), Trivia::Open { .. }) => {
            let text = text.trim();
            if !(1..=100).contains(&text.chars().count()) {
                return Err(PartyError::InvalidAnswer);
            }
            (None, Some(text.to_owned()))
        },
        _ => return Err(RoundError::InvalidChoice.into()),
    };

    let result = sqlx::query!(
        "INSERT INTO party_trivia_answers
            (round_id, guild_id, slot, user_id, choice, text)
        SELECT r.id, s.guild_id, s.slot, $2::bigint, $3::smallint,
            $4::text
        FROM party_trivia_rounds r
        JOIN party_trivia_sessions s ON s.id = r.session_id
        WHERE r.id = $1 AND r.revealed_at IS NULL AND r.deadline > now()
        FOR SHARE OF r
        ON CONFLICT (round_id, user_id) DO NOTHING",
        round.id,
        user_id,
        choice,
        text
    )
    .execute(pool)
    .await?;
    if result.rows_affected() == 1 {
        return Ok(());
    }

    if has_answered(pool, round.id, user_id).await? {
        Err(RoundError::AlreadyAnswered.into())
    } else {
        Err(RoundError::Ended.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewPost {
    pub user_id: i64,
    pub channel_id: i64,
    pub message_id: i64,
    pub text: String,
}

pub async fn has_answered(
    pool: &PgPool,
    round_id: i64,
    user_id: i64,
) -> Result<bool> {
    let answered = sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT 1 FROM party_trivia_answers WHERE round_id = $1 AND user_id = $2
        ) AS "answered!""#,
        round_id,
        user_id
    )
    .fetch_one(pool)
    .await?;
    Ok(answered)
}

pub async fn set_review_post(
    pool: &PgPool,
    round_id: i64,
    users: &[i64],
    channel_id: i64,
    message_id: i64,
) -> Result<()> {
    sqlx::query!(
        "UPDATE party_trivia_answers
        SET review_channel_id = $3, review_message_id = $4
        WHERE round_id = $1 AND user_id = ANY($2::bigint[])",
        round_id,
        users,
        channel_id,
        message_id
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn unposted(pool: &PgPool, round_id: i64) -> Result<Vec<i64>> {
    let users = sqlx::query_scalar!(
        "SELECT user_id FROM party_trivia_answers
        WHERE round_id = $1 AND verdict = 'pending' AND review_message_id IS NULL
        ORDER BY user_id",
        round_id
    )
    .fetch_all(pool)
    .await?;
    Ok(users)
}

pub async fn review_posts(
    pool: &PgPool,
    round_id: i64,
    users: &[i64],
) -> Result<Vec<ReviewPost>> {
    let rows = sqlx::query!(
        r#"SELECT user_id,
            review_channel_id AS "channel_id!",
            review_message_id AS "message_id!",
            text AS "text!"
        FROM party_trivia_answers
        WHERE round_id = $1 AND user_id = ANY($2::bigint[])
            AND review_message_id IS NOT NULL AND text IS NOT NULL
        ORDER BY user_id"#,
        round_id,
        users
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| ReviewPost {
            user_id: row.user_id,
            channel_id: row.channel_id,
            message_id: row.message_id,
            text: row.text,
        })
        .collect())
}

pub async fn answer_count(pool: &PgPool, round_id: i64) -> Result<i64> {
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM party_trivia_answers WHERE round_id = $1"#,
        round_id
    )
    .fetch_one(pool)
    .await?;
    Ok(count)
}

pub async fn claim_reveal(pool: &PgPool, round_id: i64) -> Result<bool> {
    let result = sqlx::query!(
        "UPDATE party_trivia_rounds SET revealed_at = now()
        WHERE id = $1 AND revealed_at IS NULL",
        round_id
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn answers(pool: &PgPool, round_id: i64) -> Result<Vec<Answer>> {
    let rows = sqlx::query!(
        "SELECT user_id, choice, text, verdict
        FROM party_trivia_answers
        WHERE round_id = $1
        ORDER BY answered_at, user_id",
        round_id
    )
    .fetch_all(pool)
    .await?;

    rows.into_iter()
        .map(|row| {
            let response = match (row.choice, row.text) {
                (Some(choice), None) => Response::Choice(
                    usize::try_from(choice).ok().ok_or(PartyError::InvalidTrivia)?,
                ),
                (None, Some(text)) => Response::Text(text),
                _ => return Err(PartyError::InvalidTrivia),
            };
            Ok(Answer {
                user_id: row.user_id,
                response,
                verdict: row.verdict.parse::<Verdict>()?,
            })
        })
        .collect()
}

pub async fn set_verdicts(
    pool: &PgPool,
    round_id: i64,
    grader: Grader,
    verdicts: &[(i64, bool)],
) -> Result<(usize, Vec<i64>)> {
    if verdicts.is_empty() {
        return Ok((0, Vec::new()));
    }
    let users: Vec<i64> = verdicts.iter().map(|(user, _)| *user).collect();
    let correct: Vec<bool> = verdicts.iter().map(|(_, correct)| *correct).collect();

    let rows = sqlx::query!(
        r#"UPDATE party_trivia_answers a
        SET verdict = CASE WHEN v.correct THEN 'correct' ELSE 'incorrect' END,
            graded_by = $4,
            graded_at = now()
        FROM UNNEST($2::bigint[], $3::bool[]) AS v(user_id, correct)
        WHERE a.round_id = $1 AND a.user_id = v.user_id AND a.verdict = 'pending'
        RETURNING a.user_id, v.correct AS "correct!""#,
        round_id,
        &users,
        &correct,
        grader.as_str()
    )
    .fetch_all(pool)
    .await?;

    let changed = rows.len();
    let newly_correct =
        rows.into_iter().filter(|row| row.correct).map(|row| row.user_id).collect();
    Ok((changed, newly_correct))
}

pub async fn fail_pending(pool: &PgPool, round_id: i64) -> Result<u64> {
    let result = sqlx::query!(
        "UPDATE party_trivia_answers
        SET verdict = 'incorrect', graded_by = 'auto', graded_at = now()
        WHERE round_id = $1 AND verdict = 'pending'",
        round_id
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

/// Counts each correct answer of a revealed round towards its member once;
/// returns who it counted.
pub async fn score_round(
    pool: &PgPool,
    caps: &Capabilities,
    round_id: i64,
) -> Result<Vec<i64>> {
    let mut tx = pool.begin().await?;
    let rows = sqlx::query!(
        "SELECT a.user_id, s.guild_id, s.slot, s.channel_id
        FROM party_trivia_answers a
        JOIN party_trivia_rounds r ON r.id = a.round_id
        JOIN party_trivia_sessions s ON s.id = r.session_id
        WHERE a.round_id = $1 AND a.verdict = 'correct' AND NOT a.scored
            AND r.revealed_at IS NOT NULL
        ORDER BY a.user_id
        FOR UPDATE OF a",
        round_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let Some(first) = rows.first() else {
        return Ok(Vec::new());
    };
    let slot = parse_slot(&first.slot)?;
    let guild = GuildId::new(as_u64(first.guild_id));
    let channel = GenericChannelId::new(as_u64(first.channel_id));
    let users: Vec<i64> = rows.iter().map(|row| row.user_id).collect();

    sqlx::query!(
        "UPDATE party_trivia_answers SET scored = TRUE
        WHERE round_id = $1 AND user_id = ANY($2::bigint[])",
        round_id,
        &users
    )
    .execute(&mut *tx)
    .await?;

    let bumps: Vec<Bump> = users
        .iter()
        .map(|&user| Bump { user, stat: TRIVIA_STAT, amount: 1 })
        .collect();
    let key = format!("trivia:{round_id}");
    let events = score::correct_events(slot, guild, channel, &key, &users);
    activity::enqueue(&mut tx, &events).await?;
    contracts::stats::record(&mut tx, caps, slot, Some(guild), &key, &bumps).await?;

    tx.commit().await?;
    Ok(users)
}

pub async fn latest_round(pool: &PgPool, session_id: i64) -> Result<Round> {
    sqlx::query_as!(
        RoundRow,
        r#"SELECT
            r.id, r.session_id, s.guild_id, s.application_id, s.slot, s.channel_id,
            s.host_id, s.reveal_secs, s.source, r.round_no, r.prompt_id,
            r.source_key, r.body, r.choices, r.answer, r.accepted, r.message_id,
            r.deadline AS "deadline: jiff_sqlx::Timestamp",
            r.revealed_at AS "revealed_at: jiff_sqlx::Timestamp"
        FROM party_trivia_rounds r
        JOIN party_trivia_sessions s ON s.id = r.session_id
        WHERE r.session_id = $1
        ORDER BY r.round_no DESC
        LIMIT 1"#,
        session_id
    )
    .fetch_optional(pool)
    .await?
    .ok_or(PartyError::NotFound)?
    .try_into()
}

pub async fn rounds_awaiting_review(
    pool: &PgPool,
    slot: Slot,
    application_id: i64,
) -> Result<Vec<Round>> {
    sqlx::query_as!(
        RoundRow,
        r#"SELECT
            r.id, r.session_id, s.guild_id, s.application_id, s.slot, s.channel_id,
            s.host_id, s.reveal_secs, s.source, r.round_no, r.prompt_id,
            r.source_key, r.body, r.choices, r.answer, r.accepted, r.message_id,
            r.deadline AS "deadline: jiff_sqlx::Timestamp",
            r.revealed_at AS "revealed_at: jiff_sqlx::Timestamp"
        FROM party_trivia_rounds r
        JOIN party_trivia_sessions s ON s.id = r.session_id
        WHERE s.slot = $1 AND s.application_id = $2
            AND serving_application(s.guild_id, $1) = $2
            AND NOT EXISTS (
                SELECT 1 FROM guild_slot_modules m
                WHERE m.guild_id = s.guild_id AND m.slot = $1
                    AND m.module = 'party' AND NOT m.enabled
            )
            AND r.revealed_at IS NULL
            AND r.accepted IS NOT NULL
            AND r.deadline > now() + interval '1 minute'
            AND EXISTS (
                SELECT 1 FROM party_trivia_answers a
                WHERE a.round_id = r.id AND a.verdict = 'pending'
                    AND a.review_message_id IS NULL AND a.text IS NOT NULL
                    AND a.answered_at < now() - interval '1 minute'
            )
        ORDER BY r.id"#,
        slot.as_str(),
        application_id
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(Round::try_from)
    .collect()
}

pub async fn awaiting_review(
    pool: &PgPool,
    round_id: i64,
) -> Result<Vec<(i64, String)>> {
    let rows = sqlx::query!(
        r#"SELECT user_id, text AS "text!"
        FROM party_trivia_answers
        WHERE round_id = $1 AND verdict = 'pending'
            AND review_message_id IS NULL AND text IS NOT NULL
            AND answered_at < now() - interval '1 minute'
        ORDER BY answered_at, user_id"#,
        round_id
    )
    .fetch_all(pool)
    .await?;

    Ok(rows.into_iter().map(|row| (row.user_id, row.text)).collect())
}

pub async fn session_scores(
    pool: &PgPool,
    session_id: i64,
    limit: i64,
) -> Result<Vec<(i64, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT a.user_id, count(*) AS "points!"
        FROM party_trivia_answers a
        JOIN party_trivia_rounds r ON r.id = a.round_id
        WHERE r.session_id = $1 AND r.revealed_at IS NOT NULL
            AND a.verdict = 'correct'
        GROUP BY a.user_id
        ORDER BY count(*) DESC, a.user_id
        LIMIT $2"#,
        session_id,
        limit
    )
    .fetch_all(pool)
    .await?;

    Ok(rows.into_iter().map(|row| (row.user_id, row.points)).collect())
}
