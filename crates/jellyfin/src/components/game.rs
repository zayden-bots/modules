use contracts::activity::{self, ActivityCx};
use jiff::Timestamp;
use serenity::all::{
    CreateEmbed,
    CreateInputText,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    CreateLabel,
    CreateModal,
    CreateModalComponent,
    InputTextStyle,
    UserId,
};
use zayden_core::{ComponentCtx, ModalCtx, answer, parse_modal_components};

use crate::components::GUESS_MODAL_PREFIX;
use crate::embeds::COLOUR;
use crate::error::{JellyfinError, Result};
use crate::games::round::RoundRow;
use crate::games::score::{Play, ScoreRow};

pub async fn open_guess_modal(cx: &ComponentCtx<'_>, suffix: &str) -> Result<()> {
    let modal =
        CreateModal::new(format!("{GUESS_MODAL_PREFIX}{suffix}"), "What is it?")
            .components(vec![CreateModalComponent::Label(CreateLabel::input_text(
                "Title",
                CreateInputText::new(InputTextStyle::Short, "answer")
                    .placeholder("Your guess")
                    .required(true),
            ))]);

    cx.interaction
        .create_response(&cx.ctx.http, CreateInteractionResponse::Modal(modal))
        .await?;

    Ok(())
}

pub async fn guess_submit(cx: &ModalCtx<'_>, suffix: &str) -> Result<()> {
    let round_id: i64 = suffix
        .parse()
        .map_err(|_e| JellyfinError::Internal(format!("bad round id `{suffix}`")))?;

    let mut inputs =
        parse_modal_components(cx.interaction.data.components.as_slice());
    let guess = inputs
        .remove("answer")
        .and_then(|mut v| v.pop())
        .unwrap_or_default()
        .to_string();

    let Some(round) = RoundRow::get(&cx.app.db, round_id).await? else {
        return Err(JellyfinError::RoundExpired);
    };

    let guild_id = cx.interaction.guild_id.ok_or(JellyfinError::MissingGuildId)?;
    let user_id = cx.interaction.user().id;
    let username = cx.interaction.user().name.as_str();

    let Some(answer) =
        RoundRow::claim(&cx.app.db, round_id, user_id, username).await?
    else {
        return if round.is_expired() {
            Err(JellyfinError::RoundExpired)
        } else {
            Err(JellyfinError::RoundClosed)
        };
    };

    let correct = answer::matches(&answer, &guess);
    ScoreRow::record(&cx.app.db, &cx.caps, Play {
        slot: cx.me.slot,
        guild: guild_id,
        user: user_id,
        game: &round.game,
        correct,
    })
    .await?;

    if !correct {
        RoundRow::release(&cx.app.db, round_id).await?;

        cx.interaction
            .create_response(
                &cx.ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .content(format!("`{guess}` is not it. Still open.")),
                ),
            )
            .await?;

        return Ok(());
    }

    cx.interaction
        .create_response(
            &cx.ctx.http,
            CreateInteractionResponse::UpdateMessage(
                CreateInteractionResponseMessage::new()
                    .embed(solved(
                        &answer,
                        round.reveal_image_url.as_deref(),
                        user_id,
                    ))
                    .components(Vec::new()),
            ),
        )
        .await?;

    let activity_cx =
        ActivityCx { http: &cx.ctx.http, app: &cx.app, caps: &cx.caps };
    let won = round.won(cx.me.slot, user_id, Timestamp::now());
    activity::emit(&activity_cx, &[won]).await;

    Ok(())
}

fn solved(
    answer: &str,
    reveal_image_url: Option<&str>,
    user_id: UserId,
) -> CreateEmbed<'static> {
    let embed = CreateEmbed::new()
        .title(answer.to_owned())
        .colour(COLOUR)
        .description(format!("Guessed by <@{user_id}>."));

    match reveal_image_url {
        Some(url) => {
            embed.image(url.to_owned(), Some(format!("{answer} poster").into()))
        },
        None => embed,
    }
}
