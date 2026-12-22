use std::borrow::Cow;

use async_trait::async_trait;
use contracts::umbrella::MODERATOR;
use serenity::all::{
    CommandOptionType,
    CreateCommandOption,
    EditInteractionResponse,
    GuildId,
    Message,
    MessageInteractionMetadata,
    ResolvedValue,
    User,
    UserId,
};
use sqlx::PgPool;
use zayden_core::error::CoreError;
use zayden_core::paginate::{PAGE_SIZE, Window};
use zayden_core::{
    CommandFragment,
    CommandMetadata,
    ComponentCtx,
    HandlerError,
    IdMatch,
    InvocationCtx,
    ModuleComponent,
    Umbrella,
    parse_options,
    required_option,
    update,
};

use super::moderator_metadata;
use crate::logs::{LogFilter, LogsId, PREFIX, may_turn_page, render};
use crate::{InfractionRow, ModerationError};

const ALL: &str = "all";
const RECENT: &str = "recent";

pub(super) struct Logs;

#[async_trait]
impl CommandFragment for Logs {
    fn umbrella(&self) -> &'static Umbrella {
        &MODERATOR
    }

    fn module(&self) -> Option<&'static str> {
        Some("moderation")
    }

    fn metadata(&self) -> CommandMetadata {
        moderator_metadata()
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "logs",
            "Get logs for a user",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::User,
                "user",
                "The user to get logs for",
            )
            .required(true),
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "filter",
                "The number of logs to get",
            )
            .add_string_choice("Recent", RECENT)
            .add_string_choice("All", ALL),
        )
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        cx.interaction.defer(&cx.ctx.http).await?;

        let guild_id = cx.interaction.guild_id.ok_or(CoreError::MissingGuildId)?;

        let mut options = parse_options(cx.options());

        let user: &User = required_option(&mut options, "user")?;

        let filter = match options.remove("filter") {
            Some(ResolvedValue::String(ALL)) => LogFilter::All,
            _ => LogFilter::Recent,
        };
        let id = LogsId { user: user.id, filter, page: 1 };

        let (rows, has_next) = load(&cx.app.db, guild_id, id).await?;

        if rows.is_empty() {
            let when = match filter {
                LogFilter::Recent => " in the last 6 months",
                LogFilter::All => "",
            };
            cx.interaction
                .edit_response(
                    &cx.ctx.http,
                    EditInteractionResponse::new().content(format!(
                        "{} has no infractions in this server{when}.",
                        user.name
                    )),
                )
                .await?;

            return Ok(());
        }

        let (embed, components) =
            render(format!("Logs for {}", user.name), id, &rows, has_next);
        cx.interaction
            .edit_response(
                &cx.ctx.http,
                EditInteractionResponse::new().embed(embed).components(components),
            )
            .await?;

        Ok(())
    }
}

async fn load(
    pool: &PgPool,
    guild_id: GuildId,
    id: LogsId,
) -> sqlx::Result<(Vec<InfractionRow>, bool)> {
    let window = Window::new(id.page, PAGE_SIZE);
    InfractionRow::page(pool, guild_id, id.user, id.filter.is_recent(), window).await
}

fn ran_by(message: &Message) -> Option<UserId> {
    let MessageInteractionMetadata::Command(command) =
        message.interaction_metadata.as_deref()?
    else {
        return None;
    };
    Some(command.user.id)
}

pub(super) struct LogsPager;

#[async_trait]
impl ModuleComponent for LogsPager {
    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed(PREFIX))
    }

    fn module(&self) -> Option<&'static str> {
        Some("moderation")
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        let interaction = cx.interaction;
        let guild_id = interaction.guild_id.ok_or(CoreError::MissingGuildId)?;
        let permissions =
            interaction.member.as_ref().and_then(|member| member.permissions);
        if !may_turn_page(
            interaction.user.id,
            permissions,
            ran_by(&interaction.message),
        ) {
            return Err(ModerationError::NotModerator.into());
        }

        let id = LogsId::parse(&interaction.data.custom_id)
            .ok_or(ModerationError::LogsOutOfDate)?;
        let (rows, has_next) = load(&cx.app.db, guild_id, id).await?;
        let title = interaction
            .message
            .embeds
            .first()
            .and_then(|embed| embed.title.as_ref())
            .map_or_else(|| "Logs".to_owned(), ToString::to_string);

        let (embed, components) = render(title, id, &rows, has_next);
        update(&cx.ctx.http, interaction, embed, components).await
    }
}
