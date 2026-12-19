use jiff::SignedDuration;
use serenity::all::Permissions;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::{
    Identity,
    InvocationCtx,
    StaffLevel,
    SubCommandOptions,
    after_now,
    as_i64,
    is_staff,
    optional_option,
    parse_options,
    reply,
};

use super::render::render_question;
use crate::error::{PartyError, Result};
use crate::games::guild_id;
use crate::kind::PromptKind;
use crate::prompt::Trivia;
use crate::state::PartyState;
use crate::trivia::question::parse_custom;
use crate::trivia::{Question, Round, store};
use crate::{draw, tasks};

fn ensure_staff(permissions: Option<Permissions>) -> Result<()> {
    if is_staff(permissions, StaffLevel::Moderator) {
        Ok(())
    } else {
        Err(PartyError::NotTriviaStaff)
    }
}

pub(super) async fn draw_question(
    state: &PartyState,
    pool: &PgPool,
    guild: i64,
    slot: Slot,
) -> Result<Question> {
    let prompt = draw::draw(state, pool, guild, slot, PromptKind::Trivia).await?;
    let format = prompt.trivia.ok_or(PartyError::InvalidTrivia)?;
    Ok(Question { prompt_id: Some(prompt.id), body: prompt.body, format })
}

fn custom_question(question: &str, answer: Option<&str>) -> Result<Question> {
    let new = parse_custom(question, answer)?;
    let format = new.trivia.ok_or(PartyError::InvalidTrivia)?;
    Ok(Question { prompt_id: None, body: new.body, format })
}

async fn start(
    pool: &PgPool,
    me: Identity,
    guild: i64,
    channel: i64,
    host: i64,
    reveal_secs: i32,
    question: &Question,
) -> Result<Round> {
    let session = store::create_session(
        pool,
        guild,
        me.slot,
        me.application_i64(),
        channel,
        host,
        reveal_secs,
    )
    .await?;
    let deadline = after_now(SignedDuration::from_secs(reveal_secs.into()));
    store::start_round(pool, session, 1, question, deadline)
        .await?
        .ok_or(PartyError::NotFound)
}

pub(super) async fn run(
    state: &PartyState,
    cx: &InvocationCtx<'_>,
    options: SubCommandOptions<'_>,
) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let slot = cx.me.slot;
    let pool = &cx.app.db;
    let mut options = parse_options(options);

    let settings = state.settings.get(pool, guild, slot).await?;
    let reveal_secs = match optional_option::<i64, _>(&mut options, "reveal") {
        Some(secs) => {
            i32::try_from(secs).ok().ok_or(PartyError::InvalidRevealSecs)?
        },
        None => settings.trivia.reveal_secs,
    };

    let custom = optional_option::<&str, _>(&mut options, "custom");
    let answer = optional_option::<&str, _>(&mut options, "answer");
    let question = match custom {
        Some(custom) => {
            ensure_staff(
                cx.interaction.member.as_ref().and_then(|m| m.permissions),
            )?;
            draw::ensure_enabled(state, pool, guild, slot, PromptKind::Trivia)
                .await?;
            let question = custom_question(custom, answer)?;
            let unanswered = matches!(
                &question.format,
                Trivia::Open { accepted } if accepted.is_empty()
            );
            if unanswered && settings.trivia.review_channel_id.is_none() {
                return Err(PartyError::CustomNeedsReview);
            }
            question
        },
        None => draw_question(state, pool, guild, slot).await?,
    };

    let round = start(
        pool,
        cx.me,
        guild,
        as_i64(cx.interaction.channel_id.get()),
        as_i64(cx.interaction.user.id.get()),
        reveal_secs,
        &question,
    )
    .await?;

    let (embed, components) = render_question(state, &round, 0);
    reply::<PartyError>(&cx.ctx.http, cx.interaction, embed, components).await?;

    let message = cx.interaction.get_response(&cx.ctx.http).await?;
    store::set_message(pool, round.id, as_i64(message.id.get())).await?;
    tasks::schedule_trivia(pool, cx.me.application_i64(), round.id, round.deadline)
        .await
}
