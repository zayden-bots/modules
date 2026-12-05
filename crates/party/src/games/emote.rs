use serenity::all::{
    ActionRowComponent,
    AutocompleteChoice,
    ButtonKind,
    ButtonStyle,
    CommandOptionType,
    CommandType,
    Component,
    ComponentInteraction,
    CreateAutocompleteResponse,
    CreateCommand,
    CreateCommandOption,
    CreateEmbed,
    CreateEmbedFooter,
    CreateInteractionResponse,
    CreateInteractionResponseFollowup,
    CreateInteractionResponseMessage,
    EditInteractionResponse,
    EditMessage,
    Embed,
    InteractionContext,
    Message,
    ResolvedTarget,
    ResolvedValue,
};
use zayden_core::{
    AutocompleteCtx,
    ComponentCtx,
    InvocationCtx,
    as_i64,
    button,
    button_row,
    edit_if_present,
    parse_options,
};

use crate::action::{self, Style};
use crate::blocklist::{self, GifReport};
use crate::custom_id::PartyId;
use crate::error::{PartyError, Result};
use crate::rating::Rating;
use crate::state::PartyState;

const REPORTED: &str = "Thanks. That GIF is blocked and queued for review.";

pub(super) fn definition(rating: Rating) -> CreateCommand<'static> {
    let command =
        zayden_core::guild_command("emote", "Do something to someone, with a GIF")
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "action",
                    "What to do",
                )
                .required(true)
                .set_autocomplete(true),
            )
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::User,
                    "user",
                    "Who to do it to",
                )
                .required(true),
            );
    if rating == Rating::Adult {
        command.add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "style",
                "Anime or IRL; leave empty for both",
            )
            .add_string_choice("Anime", "anime")
            .add_string_choice("IRL", "irl"),
        )
    } else {
        command
    }
}

pub(super) fn report_definition() -> CreateCommand<'static> {
    CreateCommand::new("Report GIF")
        .kind(CommandType::Message)
        .contexts(vec![InteractionContext::Guild].into())
}

fn scrub(state: &PartyState, embed: Option<&Embed>) -> CreateEmbed<'static> {
    let description =
        embed.and_then(|e| e.description.as_deref()).unwrap_or_default().to_owned();
    CreateEmbed::new()
        .colour(state.voice.colour)
        .description(description)
        .footer(CreateEmbedFooter::new("GIF removed after a report."))
}

fn gif_url(embed: Option<&Embed>) -> Result<String> {
    embed
        .and_then(|e| e.image.as_ref())
        .map(|image| image.url.to_string())
        .ok_or(PartyError::NoGif)
}

fn has_report_button(message: &Message) -> bool {
    let report_id = PartyId::EmoteReport.to_string();
    message.components.iter().any(|component| {
        let Component::ActionRow(row) = component else {
            return false;
        };
        row.components.iter().any(|child| {
            matches!(
                child,
                ActionRowComponent::Button(button)
                    if matches!(
                        &button.data,
                        ButtonKind::NonLink { custom_id, .. }
                            if custom_id.as_str() == report_id
                    )
            )
        })
    })
}

pub(super) async fn run(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    cx.interaction.guild_id.ok_or(PartyError::GuildOnly)?;
    let options = parse_options(cx.interaction.data.options());

    let Some(ResolvedValue::String(name)) = options.get("action") else {
        return Err(PartyError::MissingOption("action"));
    };
    let Some(ResolvedValue::User(target, _)) = options.get("user") else {
        return Err(PartyError::MissingOption("user"));
    };

    let action =
        action::find(state.rating, name).ok_or(PartyError::UnknownAction)?;

    let style = match options.get("style") {
        Some(ResolvedValue::String(name)) => {
            Some(Style::from_name(name).ok_or(PartyError::StyleUnavailable)?)
        },
        _ => None,
    };
    if style.is_some_and(|s| !action.has_style(s)) {
        return Err(PartyError::StyleUnavailable);
    }

    cx.interaction.defer(&cx.ctx.http).await?;

    let gif = action::first_unblocked(
        |attempt| async move {
            let source = action::source_for(action, style, attempt)?;
            match action::fetch(&cx.app.http, &state.actions, source).await {
                Ok(gif) => Some(gif),
                Err(error) => {
                    tracing::warn!(?source, %error, "party action fetch failed");
                    None
                },
            }
        },
        |url| async move {
            match blocklist::is_blocked(&cx.app.db, &url).await {
                Ok(blocked) => blocked,
                Err(error) => {
                    tracing::warn!(%error, "blocklist lookup failed");
                    true
                },
            }
        },
    )
    .await;

    let embed = CreateEmbed::new().colour(state.voice.colour);
    let (embed, components) = match gif {
        Some(gif) => (embed.image(gif.url, None), vec![button_row(vec![button(
            PartyId::EmoteReport,
            "Report GIF",
            ButtonStyle::Secondary,
        )])]),
        None => {
            (embed.footer(CreateEmbedFooter::new("No GIF this time.")), Vec::new())
        },
    };

    let line = action::line(action, cx.interaction.user.id, target.id);
    cx.interaction
        .edit_response(
            &cx.ctx.http,
            EditInteractionResponse::new()
                .content(line)
                .embed(embed)
                .components(components),
        )
        .await?;
    Ok(())
}

pub(super) async fn report_command(
    state: &PartyState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    let Some(ResolvedTarget::Message(message)) = cx.interaction.data.target() else {
        return Err(PartyError::NoGif);
    };
    cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

    if message.author.id != cx.me.user_id || !has_report_button(message) {
        return Err(PartyError::NotOurMessage);
    }
    let url = gif_url(message.embeds.first())?;
    if !state.actions.try_report(cx.interaction.user.id.get()) {
        return Err(PartyError::ReportCooldown);
    }

    blocklist::report(&cx.app.db, GifReport {
        url: &url,
        rating: state.rating,
        reason: None,
        reported_by: Some(as_i64(cx.interaction.user.id.get())),
        guild_id: cx.interaction.guild_id.map(|g| as_i64(g.get())),
    })
    .await?;

    if let Err(error) = edit_if_present(
        &cx.ctx.http,
        message.channel_id,
        message.id,
        EditMessage::new()
            .embed(scrub(state, message.embeds.first()))
            .components(Vec::new()),
    )
    .await
    {
        tracing::warn!(%error, "could not scrub reported gif message");
    }

    cx.interaction
        .edit_response(
            &cx.ctx.http,
            EditInteractionResponse::new().content(REPORTED),
        )
        .await?;
    Ok(())
}

pub(super) async fn report_button(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
) -> Result<()> {
    let interaction: &ComponentInteraction = cx.interaction;
    let message = &interaction.message;
    let url = gif_url(message.embeds.first())?;
    if !state.actions.try_report(interaction.user.id.get()) {
        return Err(PartyError::ReportCooldown);
    }

    blocklist::report(&cx.app.db, GifReport {
        url: &url,
        rating: state.rating,
        reason: None,
        reported_by: Some(as_i64(interaction.user.id.get())),
        guild_id: interaction.guild_id.map(|g| as_i64(g.get())),
    })
    .await?;

    interaction
        .create_response(
            &cx.ctx.http,
            CreateInteractionResponse::UpdateMessage(
                CreateInteractionResponseMessage::new()
                    .embed(scrub(state, message.embeds.first()))
                    .components(Vec::new()),
            ),
        )
        .await?;
    interaction
        .create_followup(
            &cx.ctx.http,
            CreateInteractionResponseFollowup::new()
                .content(REPORTED)
                .ephemeral(true),
        )
        .await?;
    Ok(())
}

pub(crate) async fn autocomplete(
    state: &PartyState,
    cx: &AutocompleteCtx<'_>,
) -> Result<()> {
    let Some(focused) = cx.interaction.data.autocomplete() else {
        return Ok(());
    };
    let style = match parse_options(cx.interaction.data.options()).get("style") {
        Some(ResolvedValue::String(name)) => Style::from_name(name),
        _ => None,
    };
    let choices: Vec<AutocompleteChoice<'static>> =
        action::matching(state.rating, style, focused.value)
            .into_iter()
            .map(|a| AutocompleteChoice::new(a.name, a.name))
            .collect();
    cx.interaction
        .create_response(
            &cx.ctx.http,
            CreateInteractionResponse::Autocomplete(
                CreateAutocompleteResponse::new().set_choices(choices),
            ),
        )
        .await?;
    Ok(())
}
