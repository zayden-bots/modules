use contracts::ActivityCx;
use jiff::{SignedDuration, Timestamp};
use serenity::all::{
    CreateInteractionResponse,
    CreateInteractionResponseFollowup,
    EditInteractionResponse,
    EditMessage,
    GenericChannelId,
    GuildId,
    MessageId,
};
use serenity::http::Http;
use sqlx::PgPool;
use zayden_app::entitlement::Tier;
use zayden_app::state::AppState;
use zayden_app::tasks::Task;
use zayden_core::{
    Capabilities,
    ComponentCtx,
    StaffLevel,
    TaskCtx,
    after_now,
    answer,
    as_i64,
    as_u64,
    edit_if_present,
    is_staff,
    server_tier,
    update,
};

use super::play::next_question;
use super::render::{render_question, render_review_done};
use super::view::latest_view;
use super::{ensure_bound, review};
use crate::draw;
use crate::error::{PartyError, Result, RoundError};
use crate::kind::PromptKind;
use crate::prompt::Trivia;
use crate::state::PartyState;
use crate::tasks::{self, TriviaClose};
use crate::trivia::grade::{self, PendingGroup};
use crate::trivia::judge::{AnswerJudge, JudgeQuestion, ModelJudge};
use crate::trivia::source::{self, Origin};
use crate::trivia::{Grader, Response, Round, Verdict, score, store};

/// Returns who it counted. A failure is only logged; the hourly sweep counts the
/// round later.
async fn count(pool: &PgPool, caps: &Capabilities, round_id: i64) -> Vec<i64> {
    match store::score_round(pool, caps, round_id).await {
        Ok(scored) => scored,
        Err(error) => {
            tracing::warn!(?error, round_id, "trivia scoring failed");
            Vec::new()
        },
    }
}

async fn model_correct(
    state: &PartyState,
    http: &Http,
    app: &AppState,
    round: &Round,
    remaining: Vec<PendingGroup>,
) -> (Vec<PendingGroup>, Vec<(i64, bool)>) {
    let Trivia::Open { accepted } = &round.question.format else {
        return (remaining, Vec::new());
    };
    if remaining.is_empty() || accepted.is_empty() {
        return (remaining, Vec::new());
    }

    let tier =
        server_tier(http, &app.entitlements, GuildId::new(as_u64(round.guild_id)))
            .await;
    if tier < Tier::Pro {
        return (remaining, Vec::new());
    }
    let judge = match ModelJudge::from_app(app) {
        Ok(Some(judge)) => judge,
        Ok(None) => return (remaining, Vec::new()),
        Err(error) => {
            tracing::warn!(?error, round_id = round.id, "trivia judge unavailable");
            return (remaining, Vec::new());
        },
    };

    let samples: Vec<String> =
        remaining.iter().map(|group| group.sample.clone()).collect();
    let question = JudgeQuestion { body: &round.question.body, accepted };
    let verdicts = match judge.judge(&question, &samples).await {
        Ok(verdicts) => verdicts,
        Err(error) => {
            tracing::warn!(?error, round_id = round.id, "trivia judge failed");
            return (remaining, Vec::new());
        },
    };

    let mut correct = Vec::new();
    let mut rest = Vec::new();
    for (index, group) in remaining.into_iter().enumerate() {
        if verdicts.get(index).copied().flatten() == Some(true) {
            state.verdicts.remember(round.key(), group.answer_key, true);
            correct.extend(group.users.into_iter().map(|user| (user, true)));
        } else {
            rest.push(group);
        }
    }
    (rest, correct)
}

async fn grade_revealed(
    state: &PartyState,
    http: &Http,
    app: &AppState,
    round: &Round,
) -> Result<()> {
    let pool = &app.db;
    let answers = store::answers(pool, round.id).await?;
    let graded =
        grade::auto_grade(&round.question, &round.key(), &answers, &state.verdicts);
    store::set_verdicts(pool, round.id, Grader::Auto, &graded.decided).await?;

    let (remaining, correct) =
        model_correct(state, http, app, round, graded.pending).await;
    store::set_verdicts(pool, round.id, Grader::Model, &correct).await?;

    let mut incorrect = Vec::new();
    if !remaining.is_empty() {
        incorrect =
            review::post_unreviewed(state, http, pool, round, remaining).await?;
        store::set_verdicts(pool, round.id, Grader::Auto, &incorrect).await?;
    }

    let mut graded_now = graded.decided;
    graded_now.extend(correct);
    graded_now.extend(incorrect);
    review::mark_posts_auto(http, pool, round, &graded_now).await;
    Ok(())
}

/// Returns who scored, or `None` when the round was already revealed. The caller
/// emits their activity once the result is on screen, even if showing it failed:
/// a counted answer is never counted again.
async fn reveal_round(
    state: &PartyState,
    http: &Http,
    app: &AppState,
    caps: &Capabilities,
    round: &Round,
) -> Result<Option<Vec<i64>>> {
    let pool = &app.db;
    if !store::claim_reveal(pool, round.id).await? {
        return Ok(None);
    }

    if let Err(error) = grade_revealed(state, http, app, round).await {
        tracing::error!(?error, round_id = round.id, "trivia grading failed");
        if let Err(error) = store::fail_pending(pool, round.id).await {
            tracing::error!(
                ?error,
                round_id = round.id,
                "trivia fallback grading failed"
            );
        }
    }

    let answers = store::answers(pool, round.id).await?;
    let scored = count(pool, caps, round.id).await;
    review::announce_winners(state, http, round, &answers).await;
    Ok(Some(scored))
}

async fn reload(pool: &PgPool, round_id: i64) -> Result<Round> {
    Ok(store::round(pool, round_id).await?.ok_or(RoundError::Ended)?)
}

pub(crate) async fn reveal_button(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round_id: i64,
) -> Result<()> {
    let pool = &cx.app.db;
    let round = reload(pool, round_id).await?;
    ensure_bound(&round, cx.interaction.guild_id, cx.me.application_i64())?;
    if round.host_id != as_i64(cx.interaction.user.id.get()) {
        return Err(RoundError::NotHost.into());
    }

    cx.interaction
        .create_response(&cx.ctx.http, CreateInteractionResponse::Acknowledge)
        .await?;

    let activity = ActivityCx { http: &cx.ctx.http, app: &cx.app, caps: &cx.caps };
    let scored =
        reveal_round(state, &cx.ctx.http, &cx.app, &cx.caps, &round).await?;
    let shown = show_revealed(state, cx, &round, scored.is_some()).await;
    score::emit_correct(&activity, &round, &scored.unwrap_or_default()).await;
    shown
}

async fn show_revealed(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round: &Round,
    revealed_now: bool,
) -> Result<()> {
    let pool = &cx.app.db;
    if revealed_now {
        tasks::cancel_trivia(pool, cx.me.application_i64(), round.id).await?;
    }
    let (embed, components) = latest_view(state, pool, round).await?;
    cx.interaction
        .edit_response(
            &cx.ctx.http,
            EditInteractionResponse::new().embed(embed).components(components),
        )
        .await?;
    Ok(())
}

async fn edit_round(
    state: &PartyState,
    http: &Http,
    pool: &PgPool,
    round: &Round,
) -> Result<()> {
    let Some(message_id) = round.message_id else {
        return Ok(());
    };
    let (embed, components) = latest_view(state, pool, round).await?;
    edit_if_present(
        http,
        GenericChannelId::new(as_u64(round.channel_id)),
        MessageId::new(as_u64(message_id)),
        EditMessage::new().embed(embed).components(components),
    )
    .await?;
    Ok(())
}

pub(crate) async fn run_task(
    state: &PartyState,
    cx: &TaskCtx<'_>,
    task: &Task,
) -> Result<()> {
    let close: TriviaClose = task.payload()?;
    let pool = &cx.app.db;
    let Some(round) = store::round(pool, close.round_id).await? else {
        return Ok(());
    };
    if Timestamp::now() < round.deadline {
        return tasks::schedule_trivia(
            pool,
            round.application_id,
            round.id,
            round.deadline,
        )
        .await;
    }

    let activity = ActivityCx { http: &cx.ctx.http, app: &cx.app, caps: &cx.caps };
    let scored =
        reveal_round(state, &cx.ctx.http, &cx.app, &cx.caps, &round).await?;
    let shown = match reload(pool, round.id).await {
        Ok(round) => edit_round(state, &cx.ctx.http, pool, &round).await,
        Err(error) => Err(error),
    };
    score::emit_correct(&activity, &round, &scored.unwrap_or_default()).await;
    shown
}

pub(crate) async fn next(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round_id: i64,
) -> Result<()> {
    let pool = &cx.app.db;
    let app = cx.me.application_i64();
    let round = reload(pool, round_id).await?;
    ensure_bound(&round, cx.interaction.guild_id, app)?;
    if round.host_id != as_i64(cx.interaction.user.id.get()) {
        return Err(RoundError::NotHost.into());
    }

    if round.revealed_at.is_none() {
        let (embed, components) = latest_view(state, pool, &round).await?;
        return update(&cx.ctx.http, cx.interaction, embed, components).await;
    }

    let guild = cx.interaction.guild_id.ok_or(PartyError::GuildOnly)?;
    let origin = source::find(&cx.caps, guild, round.slot, &round.source).await?;
    draw::ensure_enabled(
        state,
        pool,
        round.guild_id,
        round.slot,
        PromptKind::Trivia,
    )
    .await?;
    // An outside source may take longer than Discord waits for a first answer.
    let deferred = matches!(origin, Origin::Outside(_));
    if deferred {
        cx.interaction.defer(&cx.ctx.http).await?;
    }
    let question = match next_question(
        state,
        &cx.app,
        &cx.ctx.http,
        guild,
        round.slot,
        &origin,
    )
    .await
    {
        Ok(question) => question,
        // Once deferred, a returned error would be written over the round's message.
        Err(PartyError::Round(error)) if deferred => {
            cx.interaction
                .create_followup(
                    &cx.ctx.http,
                    CreateInteractionResponseFollowup::new()
                        .ephemeral(true)
                        .content(error.to_string()),
                )
                .await?;
            return Ok(());
        },
        Err(error) => return Err(error),
    };
    let deadline = after_now(SignedDuration::from_secs(round.reveal_secs.into()));
    let started = store::start_round(
        pool,
        round.session_id,
        round.round_no + 1,
        &question,
        deadline,
    )
    .await?;

    let (embed, components) = match started {
        Some(new) => {
            store::set_message(
                pool,
                new.id,
                as_i64(cx.interaction.message.id.get()),
            )
            .await?;
            tasks::schedule_trivia(pool, app, new.id, new.deadline).await?;
            render_question(state, &new, 0)
        },
        None => latest_view(state, pool, &round).await?,
    };
    if deferred {
        cx.interaction
            .edit_response(
                &cx.ctx.http,
                EditInteractionResponse::new().embed(embed).components(components),
            )
            .await?;
        return Ok(());
    }
    update(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(crate) async fn mark(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round_id: i64,
    user: i64,
    correct: bool,
) -> Result<()> {
    if !is_staff(
        cx.interaction.member.as_ref().and_then(|m| m.permissions),
        StaffLevel::Manager,
    ) {
        return Err(PartyError::NotStaff);
    }

    let pool = &cx.app.db;
    let round = reload(pool, round_id).await?;
    ensure_bound(&round, cx.interaction.guild_id, cx.me.application_i64())?;

    cx.interaction
        .create_response(&cx.ctx.http, CreateInteractionResponse::Acknowledge)
        .await?;

    let answers = store::answers(pool, round.id).await?;
    let sample = answers
        .iter()
        .find_map(|answer| match (&answer.response, answer.user_id == user) {
            (Response::Text(text), true) => Some(text.clone()),
            _ => None,
        })
        .ok_or(PartyError::NotFound)?;
    let answer_key = answer::key(&sample);

    let group: Vec<(i64, bool)> = answers
        .iter()
        .filter(|answer| answer.verdict == Verdict::Pending)
        .filter_map(|answer| match &answer.response {
            Response::Text(text) if answer::key(text) == answer_key => {
                Some((answer.user_id, correct))
            },
            Response::Text(_) | Response::Choice(_) => None,
        })
        .collect();

    let (changed, _) =
        store::set_verdicts(pool, round.id, Grader::Staff, &group).await?;
    let mut scored = Vec::new();
    if changed > 0 {
        state.verdicts.remember(round.key(), answer_key, correct);
        if round.revealed_at.is_some() {
            scored = count(pool, &cx.caps, round.id).await;
        }
    }

    let mark = Mark { user, correct, sample: &sample, group: &group };
    let shown = show_mark(state, cx, &round, &mark, changed > 0).await;
    let activity = ActivityCx { http: &cx.ctx.http, app: &cx.app, caps: &cx.caps };
    score::emit_correct(&activity, &round, &scored).await;
    shown
}

struct Mark<'a> {
    user: i64,
    correct: bool,
    sample: &'a str,
    group: &'a [(i64, bool)],
}

async fn show_mark(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round: &Round,
    mark: &Mark<'_>,
    changed: bool,
) -> Result<()> {
    let pool = &cx.app.db;
    let staff = cx.interaction.user.id.get();
    let shown_correct = if changed {
        if round.revealed_at.is_some() {
            edit_round(state, &cx.ctx.http, pool, round).await?;
        }
        review::mark_posts_staff(
            &cx.ctx.http,
            pool,
            round,
            mark.group,
            staff,
            cx.interaction.message.id,
        )
        .await;
        mark.correct
    } else {
        store::answers(pool, round.id).await?.iter().any(|answer| {
            answer.user_id == mark.user && answer.verdict == Verdict::Correct
        })
    };

    let (embed, components) =
        render_review_done(round, mark.sample, shown_correct, staff, !changed);
    cx.interaction
        .edit_response(
            &cx.ctx.http,
            EditInteractionResponse::new().embed(embed).components(components),
        )
        .await?;
    Ok(())
}
