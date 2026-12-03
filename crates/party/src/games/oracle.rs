use serenity::all::{CommandOptionType, CreateCommand, CreateCommandOption};
use zayden_core::{
    InvocationCtx,
    escape_markdown,
    guild_command,
    optional_option,
    parse_options,
    reply,
};

use super::{base_embed, guild_id};
use crate::draw;
use crate::error::{PartyError, Result};
use crate::kind::PromptKind;
use crate::state::PartyState;

pub(super) fn eight_ball_definition() -> CreateCommand<'static> {
    guild_command("8ball", "Ask the magic 8-ball.").add_option(
        CreateCommandOption::new(
            CommandOptionType::String,
            "question",
            "Your question",
        )
        .required(true)
        .max_length(200),
    )
}

pub(super) fn joke_definition() -> CreateCommand<'static> {
    guild_command("joke", "Tell a joke.")
}

pub(super) fn bored_definition() -> CreateCommand<'static> {
    guild_command("bored", "Get something to do.")
}

pub(super) fn fortune_definition() -> CreateCommand<'static> {
    guild_command("fortune", "Get your fortune.")
}

async fn post(
    state: &PartyState,
    cx: &InvocationCtx<'_>,
    kind: PromptKind,
    title: &str,
    question: Option<&str>,
) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let prompt =
        draw::draw(state, &cx.app.db, guild, cx.me.application_i64(), kind).await?;
    let mut embed = base_embed(state, title).description(prompt.body);
    if let Some(question) = question {
        embed = embed.field("Question", escape_markdown(question), false);
    }
    reply(&cx.ctx.http, cx.interaction, embed, Vec::new()).await
}

pub(super) async fn eight_ball(
    state: &PartyState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    let mut options = parse_options(cx.interaction.data.options());
    let question: &str = optional_option(&mut options, "question")
        .ok_or(PartyError::MissingOption("question"))?;
    post(
        state,
        cx,
        PromptKind::EightBall,
        state.voice.eight_ball_title,
        Some(question),
    )
    .await
}

pub(super) async fn joke(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    post(state, cx, PromptKind::Joke, state.voice.joke_title, None).await
}

pub(super) async fn bored(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    post(state, cx, PromptKind::Boredom, state.voice.bored_title, None).await
}

pub(super) async fn fortune(
    state: &PartyState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    post(state, cx, PromptKind::Fortune, state.voice.fortune_title, None).await
}
