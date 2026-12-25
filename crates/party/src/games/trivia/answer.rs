use jiff::Timestamp;
use serenity::all::{
    CreateInteractionResponse,
    CreateInteractionResponseFollowup,
    CreateInteractionResponseMessage,
    EditMessage,
    GenericChannelId,
    MessageId,
};
use zayden_core::{
    ComponentCtx,
    ModalCtx,
    as_i64,
    as_u64,
    edit_if_present,
    parse_modal_components,
    update,
};

use super::modal::answer_modal;
use super::render::letter;
use super::view::latest_view;
use super::{ensure_bound, review};
use crate::error::{PartyError, Result, RoundError};
use crate::state::PartyState;
use crate::trivia::{Response, store};

pub(crate) async fn choice(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round_id: i64,
    choice: usize,
) -> Result<()> {
    let pool = &cx.app.db;
    let round = store::round(pool, round_id).await?.ok_or(RoundError::Ended)?;
    ensure_bound(&round, cx.interaction.guild_id, cx.me.application_i64())?;
    store::answer(
        pool,
        &round,
        as_i64(cx.interaction.user().id.get()),
        &Response::Choice(choice),
        Timestamp::now(),
    )
    .await?;

    let (embed, components) = latest_view(state, pool, &round).await?;
    update::<PartyError>(&cx.ctx.http, cx.interaction, embed, components).await?;

    cx.interaction
        .create_followup(
            &cx.ctx.http,
            CreateInteractionResponseFollowup::new()
                .ephemeral(true)
                .content(format!("Locked in: {}.", letter(choice))),
        )
        .await?;

    if let Err(error) = review::post_live(
        state,
        &cx.ctx.http,
        pool,
        &round,
        as_i64(cx.interaction.user().id.get()),
        &Response::Choice(choice),
    )
    .await
    {
        tracing::warn!(?error, round_id = round.id, "trivia live review failed");
    }
    Ok(())
}

pub(crate) async fn open(cx: &ComponentCtx<'_>, round_id: i64) -> Result<()> {
    let round =
        store::round(&cx.app.db, round_id).await?.ok_or(RoundError::Ended)?;
    ensure_bound(&round, cx.interaction.guild_id, cx.me.application_i64())?;
    if !round.is_open(Timestamp::now()) {
        return Err(RoundError::Ended.into());
    }
    if store::has_answered(
        &cx.app.db,
        round.id,
        as_i64(cx.interaction.user().id.get()),
    )
    .await?
    {
        return Err(RoundError::AlreadyAnswered.into());
    }
    cx.interaction
        .create_response(
            &cx.ctx.http,
            CreateInteractionResponse::Modal(answer_modal(round_id)),
        )
        .await?;
    Ok(())
}

pub(crate) async fn open_submit(
    state: &PartyState,
    cx: &ModalCtx<'_>,
    round_id: i64,
) -> Result<()> {
    let pool = &cx.app.db;
    let round = store::round(pool, round_id).await?.ok_or(RoundError::Ended)?;
    ensure_bound(&round, cx.interaction.guild_id, cx.me.application_i64())?;

    let mut inputs =
        parse_modal_components(cx.interaction.data.components.as_slice());
    let text = inputs
        .remove("answer")
        .and_then(|mut values| values.pop())
        .map_or_default(std::borrow::Cow::into_owned);
    let user_id = as_i64(cx.interaction.user().id.get());
    store::answer(
        pool,
        &round,
        user_id,
        &Response::Text(text.clone()),
        Timestamp::now(),
    )
    .await?;

    cx.interaction
        .create_response(
            &cx.ctx.http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new().ephemeral(true).content(
                    format!("Locked in: `{}`", text.trim().replace('`', "")),
                ),
            ),
        )
        .await?;

    if let Err(error) = review::post_live(
        state,
        &cx.ctx.http,
        pool,
        &round,
        user_id,
        &Response::Text(text.trim().to_owned()),
    )
    .await
    {
        tracing::warn!(?error, round_id = round.id, "trivia live review failed");
    }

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
