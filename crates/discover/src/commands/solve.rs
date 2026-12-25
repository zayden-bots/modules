use std::time::Duration;

use contracts::activity::{self, ActivityCx};
use jiff::Timestamp;
use serenity::all::{
    CreateAllowedMentions,
    CreateInteractionResponse,
    CreateMessage,
    EditInteractionResponse,
    MessageReference,
    MessageReferenceKind,
    UserId,
};
use zayden_core::{ComponentCtx, ModalCtx, parse_modal_components};

use crate::attempts::{Outcome, Solver};
use crate::chess;
use crate::error::{DiscoverError, Result};
use crate::solve::Answer;
use crate::state::DiscoverState;

/// Discord drops a button press that isn't answered within three seconds.
const LOOKUP_BUDGET: Duration = Duration::from_millis(1500);

const OVER: &str = "That puzzle is over.";
const UNREADABLE: &str = "I couldn't read those moves, so that didn't use a try. \
    Write them like `Nf3` or `g1f3`, with a space between moves.";
const IMPOSSIBLE: &str = "Your first move isn't possible in this position, so that \
    didn't use a try.";
const AMBIGUOUS: &str = "More than one of your pieces can make that first move, so \
    that didn't use a try. Say which one, like `Nbd2` or `b1d2`.";

pub(super) async fn open(
    state: &DiscoverState,
    cx: &ComponentCtx<'_>,
    id: &str,
) -> Result<()> {
    let solver = Solver {
        guild: cx.interaction.guild_id.ok_or(DiscoverError::GuildOnly)?,
        slot: cx.me.slot,
        user: cx.interaction.user().id,
        puzzle: id,
    };
    // When Lichess is slow the form opens anyway: `submit` checks again.
    let lookup = state.daily_puzzle(&cx.app.http, Timestamp::now());
    if let Ok(Ok(daily)) = tokio::time::timeout(LOOKUP_BUDGET, lookup).await
        && daily.id != id
    {
        cx.ephemeral(OVER).await?;
        return Ok(());
    }
    let progress = solver.progress(&cx.app.db).await?;
    if let Some(closed) = progress.closed() {
        cx.ephemeral(closed.reply()).await?;
        return Ok(());
    }

    cx.interaction
        .create_response(
            &cx.ctx.http,
            CreateInteractionResponse::Modal(chess::solve_form(
                id,
                progress.solution_seen,
            )),
        )
        .await?;
    Ok(())
}

pub(super) async fn submit(
    state: &DiscoverState,
    cx: &ModalCtx<'_>,
    id: &str,
) -> Result<()> {
    let solver = Solver {
        guild: cx.interaction.guild_id.ok_or(DiscoverError::GuildOnly)?,
        slot: cx.me.slot,
        user: cx.interaction.user().id,
        puzzle: id,
    };
    cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

    let puzzle = state.daily_puzzle(&cx.app.http, Timestamp::now()).await?;
    if puzzle.id != id {
        return reply(cx, OVER).await;
    }
    let mut inputs = parse_modal_components(&cx.interaction.data.components);
    let text = inputs
        .remove(chess::MOVES_FIELD)
        .and_then(|mut values| values.pop())
        .unwrap_or_default();
    let right = match puzzle.line.check(&text) {
        Answer::Right => true,
        Answer::Wrong => false,
        Answer::Unreadable => return reply(cx, UNREADABLE).await,
        Answer::Impossible => return reply(cx, IMPOSSIBLE).await,
        Answer::Ambiguous => return reply(cx, AMBIGUOUS).await,
    };

    let outcome = solver.submit(&cx.app.db, &cx.caps, right).await?;
    let replied = reply(cx, &outcome.reply()).await;
    if let Outcome::Solved { first } = outcome {
        if first {
            announce(cx, solver.user).await;
        }
        let activity =
            ActivityCx { http: &cx.ctx.http, app: &cx.app, caps: &cx.caps };
        activity::emit(&activity, &[solver.game_won(cx.interaction.channel_id)])
            .await;
    }
    replied
}

async fn reply(cx: &ModalCtx<'_>, content: &str) -> Result<()> {
    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().content(content))
        .await?;
    Ok(())
}

async fn announce(cx: &ModalCtx<'_>, user: UserId) {
    let channel = cx.interaction.channel_id;
    let mut message = CreateMessage::new()
        .content(format!(
            "♟️ <@{user}> is the first here to solve today's chess puzzle!"
        ))
        .allowed_mentions(CreateAllowedMentions::new());
    if let Some(puzzle) = &cx.interaction.message {
        message = message.reference_message(
            MessageReference::new(MessageReferenceKind::Default, channel)
                .message_id(puzzle.id)
                .fail_if_not_exists(false),
        );
    }
    if let Err(error) = channel.send_message(&cx.ctx.http, message).await {
        tracing::warn!(?error, channel_id = %channel, "chess announcement failed");
    }
}
