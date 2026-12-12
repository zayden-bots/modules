use jiff::Timestamp;
use serenity::all::{
    ChannelType,
    CommandOptionType,
    CreateCommand,
    CreateCommandOption,
    EditInteractionResponse,
    GenericInteractionChannel,
    Permissions,
    ResolvedValue,
};
use zayden_core::{
    InvocationCtx,
    StaffLevel,
    as_i64,
    guild_command,
    is_staff,
    optional_option,
    parse_options,
};

use crate::error::{PartyError, Result};
use crate::kind::PromptKind;
use crate::state::PartyState;
use crate::{qotd, settings};

pub(super) fn definition() -> CreateCommand<'static> {
    guild_command("qotd", "Question of the day.")
        .default_member_permissions(Permissions::MANAGE_GUILD)
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "setup",
                "Post a daily question in a channel.",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Channel,
                    "channel",
                    "Where to post",
                )
                .required(true)
                .channel_types(vec![ChannelType::Text, ChannelType::News]),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "hour",
                    "Hour to post, in UTC (0-23)",
                )
                .required(true)
                .min_int_value(0)
                .max_int_value(23),
            ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "now",
            "Post a question right now.",
        ))
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "skip",
            "Skip today's question.",
        ))
}

pub(super) async fn run(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = super::guild_id(cx.interaction.guild_id)?;
    if !is_staff(
        cx.interaction.member.as_ref().and_then(|m| m.permissions),
        StaffLevel::Manager,
    ) {
        return Err(PartyError::NotManager);
    }
    let (name, sub) = cx
        .interaction
        .data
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
    cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

    let pool = &cx.app.db;
    let app = cx.me.application_i64();
    let today = qotd::today(Timestamp::now());

    let content = match name {
        "setup" => {
            let mut options = parse_options(sub);
            let channel: &GenericInteractionChannel =
                optional_option(&mut options, "channel")
                    .ok_or(PartyError::MissingOption("channel"))?;
            let hour: i64 = optional_option(&mut options, "hour")
                .ok_or(PartyError::MissingOption("hour"))?;
            let hour = i16::try_from(hour)
                .ok()
                .filter(|h| (0..=23).contains(h))
                .ok_or(PartyError::MissingOption("hour"))?;
            let channel_id = channel.id().get();

            settings::set_qotd(
                pool,
                guild,
                app,
                Some(as_i64(channel_id)),
                Some(hour),
            )
            .await?;
            state.settings.invalidate(guild, app).await;
            let enabled = state
                .settings
                .get(pool, guild, app)
                .await?
                .is_enabled(PromptKind::Qotd);

            let mut content = format!(
                "{} will post daily in <#{channel_id}> at {hour:02}:00 UTC.",
                state.voice.qotd_title
            );
            if !enabled {
                content.push_str(
                    " QOTD prompts are turned off in this server, so nothing will post until they're turned back on.",
                );
            }
            content
        },
        "now" => {
            let current = settings::get(pool, guild, app).await?;
            let channel = current
                .qotd_channel_id
                .filter(|id| *id > 0)
                .ok_or(PartyError::QotdNotSetUp)?;
            qotd::post::post(&cx.ctx.http, state, pool, &current, today)
                .await
                .map_err(|error| {
                    if let PartyError::Discord(source) = &error {
                        tracing::warn!(error = ?source, guild_id = guild, "qotd now post failed");
                        PartyError::QotdPostFailed
                    } else {
                        error
                    }
                })?;
            settings::mark_qotd_posted(pool, guild, app, today).await?;
            state.settings.invalidate(guild, app).await;
            format!("Posted in <#{channel}>.")
        },
        "skip" => {
            let current = settings::get(pool, guild, app).await?;
            current
                .qotd_channel_id
                .filter(|id| *id > 0)
                .ok_or(PartyError::QotdNotSetUp)?;
            settings::mark_qotd_posted(pool, guild, app, today).await?;
            state.settings.invalidate(guild, app).await;
            let mut content = String::from("Skipped today's question.");
            if let Some(hour) = current.qotd_hour_utc {
                content = format!(
                    "{content} The next one posts tomorrow at {hour:02}:00 UTC."
                );
            }
            content
        },
        _ => return Err(PartyError::MissingOption("subcommand")),
    };

    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().content(content))
        .await?;
    Ok(())
}
