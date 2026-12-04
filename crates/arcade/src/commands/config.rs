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
    as_i64,
    guild_command,
    optional_option,
    parse_options,
};

use super::{can_manage, guild_id};
use crate::error::{ArcadeError, Result};
use crate::state::ArcadeState;
use crate::{counting, settings};

fn channel_option(
    name: &'static str,
    description: &'static str,
) -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::SubCommand, name, description)
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Channel,
                "channel",
                "Channel",
            )
            .required(true)
            .channel_types(vec![ChannelType::Text, ChannelType::News]),
        )
}

pub(super) fn definition() -> CreateCommand<'static> {
    guild_command("arcade-config", "Set up the arcade.")
        .default_member_permissions(Permissions::MANAGE_GUILD)
        .add_option(channel_option("pie-add", "Let pies spawn in a channel."))
        .add_option(channel_option("pie-remove", "Stop pies in a channel."))
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "pie-rate",
                "Chance that a message spawns a pie.",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "percent",
                    "Chance in percent (0-100)",
                )
                .required(true)
                .min_int_value(0)
                .max_int_value(100),
            ),
        )
        .add_option(channel_option("counting", "Set the counting channel."))
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "counting-off",
            "Turn the counting channel off.",
        ))
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "show",
            "Show the arcade settings.",
        ))
}

fn mention_list(ids: &[i64]) -> String {
    if ids.is_empty() {
        return "none".to_owned();
    }
    ids.iter().map(|id| format!("<#{id}>")).collect::<Vec<_>>().join(", ")
}

pub(super) async fn run(state: &ArcadeState, cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    if !can_manage(cx.interaction.member.as_ref().and_then(|m| m.permissions)) {
        return Err(ArcadeError::NotManager);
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
        .ok_or(ArcadeError::MissingOption("subcommand"))?;
    cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

    let pool = &cx.app.db;
    let mut options = parse_options(sub);

    let content = match name {
        "pie-add" => {
            let channel: &GenericInteractionChannel =
                optional_option(&mut options, "channel")
                    .ok_or(ArcadeError::MissingOption("channel"))?;
            let id = channel.id().get();
            let ids = settings::add_pie_channel(pool, guild, as_i64(id)).await?;
            format!(
                "Pies can now spawn in <#{id}>. Pie channels: {}.",
                mention_list(&ids)
            )
        },
        "pie-remove" => {
            let channel: &GenericInteractionChannel =
                optional_option(&mut options, "channel")
                    .ok_or(ArcadeError::MissingOption("channel"))?;
            let id = channel.id().get();
            settings::remove_pie_channel(pool, guild, as_i64(id)).await?;
            format!("Pies will no longer spawn in <#{id}>.")
        },
        "pie-rate" => {
            let percent: i64 = optional_option(&mut options, "percent")
                .ok_or(ArcadeError::MissingOption("percent"))?;
            settings::set_pie_rate(pool, guild, percent).await?;
            format!(
                "Each message in a pie channel now has a {percent}% chance to spawn a pie (at most one every 2 minutes per channel)."
            )
        },
        "counting" => {
            let channel: &GenericInteractionChannel =
                optional_option(&mut options, "channel")
                    .ok_or(ArcadeError::MissingOption("channel"))?;
            let id = channel.id().get();
            counting::set_channel(pool, guild, as_i64(id)).await?;
            format!("Counting is on in <#{id}>. Start from 1.")
        },
        "counting-off" => {
            counting::disable(pool, guild).await?;
            "Counting is off. Best and fails are kept.".to_owned()
        },
        "show" => {
            let config = settings::load(pool, guild).await?;
            let counting = config
                .counting_channel_id
                .map_or_else(|| "off".to_owned(), |id| format!("<#{id}>"));
            format!(
                "Pie channels: {}\nPie chance: {}%\nCounting: {counting}",
                mention_list(&config.pie_channel_ids),
                config.pie_rate
            )
        },
        _ => return Err(ArcadeError::MissingOption("subcommand")),
    };
    state.config.invalidate(guild).await;

    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().content(content))
        .await?;
    Ok(())
}
