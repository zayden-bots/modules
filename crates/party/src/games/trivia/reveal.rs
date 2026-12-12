use jiff::{SignedDuration, Timestamp};
use serenity::all::{
    CreateInteractionResponse,
    CreateMessage,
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
    ComponentCtx,
    StaffLevel,
    TaskCtx,
    after_now,
    as_i64,
    as_u64,
    edit_if_present,
    is_staff,
    server_tier,
    update,
};

use super::ensure_bound;
use super::play::draw_question;
use super::render::{render_question, render_review, render_review_done};
use super::view::latest_view;
use crate::error::{PartyError, Result, RoundError};
use crate::games::guild_id;
use crate::prompt::Trivia;
use crate::state::PartyState;
use crate::tasks::{self, TriviaClose};
use crate::trivia::grade::{self, PendingGroup};
use crate::trivia::judge::{AnswerJudge, JudgeQuestion, ModelJudge};
use crate::trivia::{Grader, Response, Round, Verdict, roles, store};

async fn sync_tiers(
    http: &Http,
    pool: &PgPool,
    round: &Round,
    users: impl IntoIterator<Item = i64>,
) {
    for user in users {
        if let Err(error) =
            roles::sync_tier(http, pool, round.guild_id, round.application_id, user)
                .await
        {
            tracing::warn!(?error, user_id = user, "trivia tier sync failed");
        }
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
            state.verdicts.remember(round.key(), group.normalized, true);
            correct.extend(group.users.into_iter().map(|user| (user, true)));
        } else {
            rest.push(group);
        }
    }
    (rest, correct)
}

async fn review_or_fail(
    state: &PartyState,
    http: &Http,
    pool: &PgPool,
    round: &Round,
    remaining: Vec<PendingGroup>,
) -> Vec<(i64, bool)> {
    let channel = match state
        .settings
        .get(pool, round.guild_id, round.application_id)
        .await
    {
        Ok(settings) => settings.trivia.review_channel_id,
        Err(error) => {
            tracing::warn!(?error, round_id = round.id, "trivia settings failed");
            None
        },
    };

    let mut incorrect = Vec::new();
    for group in remaining {
        let Some(channel) = channel else {
            incorrect.extend(group.users.iter().map(|user| (*user, false)));
            continue;
        };
        let (embed, components) = render_review(round, &group.sample, &group.users);
        let posted = GenericChannelId::new(as_u64(channel))
            .send_message(
                http,
                CreateMessage::new().embed(embed).components(components),
            )
            .await;
        if let Err(error) = posted {
            tracing::warn!(?error, round_id = round.id, "trivia review post failed");
            incorrect.extend(group.users.iter().map(|user| (*user, false)));
        }
    }
    incorrect
}

async fn grade_revealed(
    state: &PartyState,
    http: &Http,
    app: &AppState,
    round: &Round,
) -> Result<Vec<i64>> {
    let pool = &app.db;
    let answers = store::answers(pool, round.id).await?;
    let graded =
        grade::auto_grade(&round.question, round.key(), &answers, &state.verdicts);
    let (_, mut newly) =
        store::set_verdicts(pool, round.id, Grader::Auto, &graded.decided).await?;

    let (remaining, correct) =
        model_correct(state, http, app, round, graded.pending).await;
    let (_, model_newly) =
        store::set_verdicts(pool, round.id, Grader::Model, &correct).await?;
    newly.extend(model_newly);

    if !remaining.is_empty() {
        let incorrect = review_or_fail(state, http, pool, round, remaining).await;
        store::set_verdicts(pool, round.id, Grader::Auto, &incorrect).await?;
    }
    Ok(newly)
}

pub(crate) async fn reveal_round(
    state: &PartyState,
    http: &Http,
    app: &AppState,
    round: &Round,
) -> Result<bool> {
    let pool = &app.db;
    if !store::claim_reveal(pool, round.id).await? {
        return Ok(false);
    }

    match grade_revealed(state, http, app, round).await {
        Ok(newly) => sync_tiers(http, pool, round, newly).await,
        Err(error) => {
            tracing::error!(?error, round_id = round.id, "trivia grading failed");
            if let Err(error) = store::fail_pending(pool, round.id).await {
                tracing::error!(
                    ?error,
                    round_id = round.id,
                    "trivia fallback grading failed"
                );
            }
        },
    }
    Ok(true)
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

    if reveal_round(state, &cx.ctx.http, &cx.app, &round).await? {
        tasks::cancel_trivia(pool, cx.me.application_i64(), round.id).await?;
    }

    let (embed, components) = latest_view(state, pool, &round).await?;
    cx.interaction
        .edit_response(
            &cx.ctx.http,
            EditInteractionResponse::new().embed(embed).components(components),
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

    reveal_round(state, &cx.ctx.http, &cx.app, &round).await?;

    let round = reload(pool, close.round_id).await?;
    let Some(message_id) = round.message_id else {
        return Ok(());
    };
    let (embed, components) = latest_view(state, pool, &round).await?;
    edit_if_present(
        &cx.ctx.http,
        GenericChannelId::new(as_u64(round.channel_id)),
        MessageId::new(as_u64(message_id)),
        EditMessage::new().embed(embed).components(components),
    )
    .await?;
    Ok(())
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

    let guild = guild_id(cx.interaction.guild_id)?;
    let question = draw_question(state, pool, guild, app).await?;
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
    let normalized = grade::normalize(&sample);

    let group: Vec<(i64, bool)> = answers
        .iter()
        .filter(|answer| answer.verdict == Verdict::Pending)
        .filter_map(|answer| match &answer.response {
            Response::Text(text) if grade::normalize(text) == normalized => {
                Some((answer.user_id, correct))
            },
            Response::Text(_) | Response::Choice(_) => None,
        })
        .collect();

    let (changed, newly) =
        store::set_verdicts(pool, round.id, Grader::Staff, &group).await?;
    let (shown_correct, already) = if changed > 0 {
        state.verdicts.remember(round.key(), normalized, correct);
        sync_tiers(&cx.ctx.http, pool, &round, newly).await;

        if let Some(message_id) = round.message_id {
            let (embed, components) = latest_view(state, pool, &round).await?;
            edit_if_present(
                &cx.ctx.http,
                GenericChannelId::new(as_u64(round.channel_id)),
                MessageId::new(as_u64(message_id)),
                EditMessage::new().embed(embed).components(components),
            )
            .await?;
        }
        (correct, false)
    } else {
        let stored = store::answers(pool, round.id)
            .await?
            .into_iter()
            .find(|answer| answer.user_id == user)
            .map(|answer| answer.verdict);
        (stored == Some(Verdict::Correct), true)
    };

    let (embed, components) = render_review_done(
        &round,
        &sample,
        shown_correct,
        cx.interaction.user.id.get(),
        already,
    );
    cx.interaction
        .edit_response(
            &cx.ctx.http,
            EditInteractionResponse::new().embed(embed).components(components),
        )
        .await?;
    Ok(())
}
