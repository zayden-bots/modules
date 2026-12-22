use jiff::{SignedDuration, Timestamp};
use rand::RngExt;
use serenity::all::{Colour, CommandOptionType, CreateCommandOption, CreateEmbed};
use zayden_core::{InvocationCtx, after_now, reply};

use crate::error::{ArcadeError, Result};
use crate::scramble::{ROUND_SECS, scramble_with, spaced};
use crate::state::{ArcadeState, ScrambleRound};
use crate::tasks::{self, SCRAMBLE_CLOSE, ScramblePayload};
use crate::words;

pub(super) fn definition() -> CreateCommandOption<'static> {
    CreateCommandOption::new(
        CommandOptionType::SubCommand,
        "scramble",
        "Start a word scramble in this channel.",
    )
}

fn pick() -> Option<(String, String)> {
    let list = words::scramble();
    let mut rng = rand::rng();
    let word = list.get(rng.random_range(0..list.len().max(1)))?;
    Some((word.clone(), scramble_with(word, &mut rng)))
}

pub(super) async fn run(state: &ArcadeState, cx: &InvocationCtx<'_>) -> Result<()> {
    let (word, scrambled) = pick().ok_or(ArcadeError::NoWords)?;
    let round = rand::random::<u64>();
    let deadline = after_now(SignedDuration::from_secs(ROUND_SECS));
    let channel = cx.interaction.channel_id.get();

    let started = state.scrambles.start(channel, ScrambleRound {
        round,
        word: word.clone(),
        message_id: None,
        deadline,
    });
    if !started {
        return Err(ArcadeError::ScrambleRunning);
    }

    let embed = CreateEmbed::new()
        .title("Word Scramble")
        .colour(Colour::BLUE)
        .description(format!(
            "Unscramble this word:\n## {}\nType your answer in this channel. Ends <t:{}:R>.",
            spaced(&scrambled),
            deadline.as_second()
        ));
    if let Err(error) =
        reply::<ArcadeError>(&cx.ctx.http, cx.interaction, embed, Vec::new()).await
    {
        let _ = state.scrambles.finish(channel, round);
        return Err(error);
    }

    let result = schedule_close(state, cx, channel, round, word, deadline).await;
    if result.is_err() {
        let _ = state.scrambles.finish(channel, round);
    }
    result
}

async fn schedule_close(
    state: &ArcadeState,
    cx: &InvocationCtx<'_>,
    channel: u64,
    round: u64,
    word: String,
    deadline: Timestamp,
) -> Result<()> {
    let message = cx.interaction.get_response(&cx.ctx.http).await?;
    state.scrambles.set_message(channel, round, message.id.get());
    let payload = ScramblePayload {
        round,
        channel_id: channel,
        message_id: message.id.get(),
        word,
    };
    tasks::schedule(
        &cx.app.db,
        cx.me.application_i64(),
        SCRAMBLE_CLOSE,
        tasks::scramble_key(round),
        serde_json::to_value(payload)?,
        deadline,
    )
    .await
}
