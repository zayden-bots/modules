use serenity::all::{
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    EditInteractionResponse,
    GenericInteractionChannel,
    ResolvedValue,
};
use zayden_app::mod_log::Editor;
use zayden_core::text::truncate;
use zayden_core::{
    InvocationCtx,
    ModalCtx,
    StaffLevel,
    as_i64,
    is_staff,
    optional_option,
    parse_modal_components,
    parse_options,
};

use super::modal::question_modal;
use crate::custom_id::PartyId;
use crate::deck::{self, Source};
use crate::error::{PartyError, Result};
use crate::games::guild_id;
use crate::kind::PromptKind;
use crate::prompt::Trivia;
use crate::settings;
use crate::state::PartyState;
use crate::trivia::question::{QuestionFields, parse_question};
use crate::trivia::{config, reveal_label};

const PAGE_SIZE: usize = 10;

fn integer(value: i64, name: &'static str) -> Result<i32> {
    i32::try_from(value).ok().ok_or(PartyError::MissingOption(name))
}

pub(crate) async fn run(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    if !is_staff(
        cx.interaction.member().and_then(|m| m.permissions),
        StaffLevel::Manager,
    ) {
        return Err(PartyError::NotManager);
    }
    let (name, sub) = cx
        .options()
        .into_iter()
        .find_map(|option| {
            if let ResolvedValue::SubCommand(sub) = option.value {
                Some((option.name, sub))
            } else {
                None
            }
        })
        .ok_or(PartyError::MissingOption("subcommand"))?;

    if name == "question-add" {
        let modal = question_modal(
            PartyId::TriviaAddModal.to_string(),
            "Add trivia question",
            None,
        );
        cx.interaction
            .create_response(&cx.ctx.http, CreateInteractionResponse::Modal(modal))
            .await?;
        return Ok(());
    }
    cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

    let pool = &cx.app.db;
    let slot = cx.me.slot;
    let mut options = parse_options(sub);

    let content = match name {
        "show" => {
            let trivia = settings::get(pool, guild, slot).await?.trivia;
            let review = trivia
                .review_channel_id
                .map_or_else(|| "Off".to_owned(), |id| format!("<#{id}>"));
            let review_correct = if trivia.review_correct { "On" } else { "Off" };
            format!(
                "Reveal time: {}\nReview channel: {review}\nPost auto-correct answers: {review_correct}\nRole rewards: /admin milestones and the dashboard's Rewards page",
                reveal_label(trivia.reveal_secs),
            )
        },
        "reveal" | "review-channel" | "review-correct" => {
            let mut trivia = settings::get(pool, guild, slot).await?.trivia;
            let message = match name {
                "reveal" => {
                    let secs: i64 = optional_option(&mut options, "duration")
                        .ok_or(PartyError::MissingOption("duration"))?;
                    trivia.reveal_secs = integer(secs, "duration")?;
                    format!(
                        "Default reveal time set to {}.",
                        reveal_label(trivia.reveal_secs)
                    )
                },
                "review-channel" => {
                    let channel: Option<&GenericInteractionChannel> =
                        optional_option(&mut options, "channel");
                    trivia.review_channel_id =
                        channel.map(|channel| as_i64(channel.id().get()));
                    trivia.review_channel_id.map_or_else(
                        || "Review channel cleared.".to_owned(),
                        |id| format!("Answer reviews will post in <#{id}>."),
                    )
                },
                "review-correct" => {
                    let enabled: bool = optional_option(&mut options, "enabled")
                        .ok_or(PartyError::MissingOption("enabled"))?;
                    trivia.review_correct = enabled;
                    match (enabled, trivia.review_channel_id) {
                        (true, Some(id)) => {
                            format!("Auto-correct answers will also post in <#{id}>.")
                        },
                        (true, None) => {
                            "Auto-correct answers will post once a review channel is set."
                                .to_owned()
                        },
                        (false, _) => {
                            "Auto-correct answers will no longer post for review."
                                .to_owned()
                        },
                    }
                },
                _ => return Err(PartyError::MissingOption("subcommand")),
            };
            config::save(pool, guild, slot, &trivia, cx.editor()).await?;
            state.settings.invalidate(guild, slot).await;
            message
        },
        "questions" => {
            let page: i64 = optional_option(&mut options, "page").unwrap_or(1);
            let skip = usize::try_from(page.saturating_sub(1))
                .unwrap_or_default()
                .saturating_mul(PAGE_SIZE);
            let lines = deck::list(pool, guild, state.rating, PromptKind::Trivia)
                .await?
                .into_iter()
                .filter(|entry| entry.source == Source::Custom)
                .skip(skip)
                .take(PAGE_SIZE)
                .map(|entry| {
                    let kind = match entry.prompt.trivia {
                        Some(Trivia::Choice { .. }) => "MC",
                        _ => "Open",
                    };
                    let disabled = if entry.active { "" } else { " · disabled" };
                    let body = entry.prompt.body.replace('\n', " ");
                    format!(
                        "`#{}` {} · {kind}{disabled}",
                        entry.prompt.id,
                        truncate(&body, 80, "…")
                    )
                })
                .collect::<Vec<_>>();
            if lines.is_empty() {
                "No custom questions".to_owned()
            } else {
                lines.join("\n")
            }
        },
        "question-disable" => {
            let id: i64 = optional_option(&mut options, "id")
                .ok_or(PartyError::MissingOption("id"))?;
            deck::set_active(
                pool,
                guild,
                state.rating,
                id,
                false,
                slot,
                cx.editor(),
            )
            .await?;
            format!("Disabled question #{id}")
        },
        _ => return Err(PartyError::MissingOption("subcommand")),
    };

    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().content(content))
        .await?;
    Ok(())
}

pub(crate) async fn add_modal_submit(
    state: &PartyState,
    cx: &ModalCtx<'_>,
) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;

    let mut inputs =
        parse_modal_components(cx.interaction.data.components.as_slice());
    let mut text = |name: &str| {
        inputs
            .remove(name)
            .and_then(|mut values| values.pop())
            .map_or_default(std::borrow::Cow::into_owned)
    };
    let fields = QuestionFields {
        question: text("question"),
        answer: text("answer"),
        wrong: text("wrong"),
        accept: text("accept"),
    };
    let new = parse_question(fields, rand::random_range(0..4))?;
    let slot = cx.me.slot;
    let by = Editor { user: as_i64(cx.interaction.user().id.get()), slot };
    let prompt = deck::add(
        &cx.app.db,
        guild,
        state.rating,
        PromptKind::Trivia,
        new,
        slot,
        by,
    )
    .await?;

    cx.interaction
        .create_response(
            &cx.ctx.http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .ephemeral(true)
                    .content(format!("Added question #{}", prompt.id)),
            ),
        )
        .await?;
    Ok(())
}
