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

use super::guild_id;
use crate::error::{DiscoverError, Result};
use crate::settings;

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
    guild_command("discover-config", "Set up daily chess and free-game posts.")
        .default_member_permissions(Permissions::MANAGE_GUILD)
        .add_option(
            channel_option("chess", "Post the daily chess puzzle in a channel.")
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "hour",
                        "UTC hour to post (default 12)",
                    )
                    .min_int_value(0)
                    .max_int_value(23),
                ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "chess-off",
            "Turn the daily chess puzzle off.",
        ))
        .add_option(channel_option(
            "freegames",
            "Announce new free-game giveaways in a channel.",
        ))
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "freegames-off",
            "Turn free-game announcements off.",
        ))
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "show",
            "Show the discover settings.",
        ))
}

fn channel_mention(id: Option<i64>) -> String {
    id.map_or_else(|| "off".to_owned(), |id| format!("<#{id}>"))
}

pub(super) async fn run(cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    if !is_staff(
        cx.interaction.member.as_ref().and_then(|m| m.permissions),
        StaffLevel::Manager,
    ) {
        return Err(DiscoverError::NotManager);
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
        .ok_or(DiscoverError::MissingOption("subcommand"))?;
    cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

    let pool = &cx.app.db;
    let mut options = parse_options(sub);

    let content = match name {
        "chess" => {
            let channel: &GenericInteractionChannel =
                optional_option(&mut options, "channel")
                    .ok_or(DiscoverError::MissingOption("channel"))?;
            let id = channel.id().get();
            let hour = optional_option::<i64, _>(&mut options, "hour")
                .map(settings::validate_hour)
                .transpose()?;
            settings::set_chess(pool, guild, as_i64(id), hour).await?;
            let hour = settings::get(pool, guild).await?.chess_hour_utc;
            format!(
                "The daily chess puzzle will post in <#{id}> at {hour:02}:00 UTC."
            )
        },
        "chess-off" => {
            settings::clear_chess(pool, guild).await?;
            "Daily chess posts are off.".to_owned()
        },
        "freegames" => {
            let channel: &GenericInteractionChannel =
                optional_option(&mut options, "channel")
                    .ok_or(DiscoverError::MissingOption("channel"))?;
            let id = channel.id().get();
            settings::set_freegames(pool, guild, as_i64(id)).await?;
            format!("New free-game giveaways will post in <#{id}> (checked hourly).")
        },
        "freegames-off" => {
            settings::clear_freegames(pool, guild).await?;
            "Free-game posts are off.".to_owned()
        },
        "show" => {
            let config = settings::get(pool, guild).await?;
            let last = config
                .chess_last_posted
                .map_or_else(|| "never".to_owned(), |date| date.to_string());
            format!(
                "Daily chess: {} at {:02}:00 UTC (last posted: {last})\nFree games: {}",
                channel_mention(config.chess_channel_id),
                config.chess_hour_utc,
                channel_mention(config.freegames_channel_id)
            )
        },
        _ => return Err(DiscoverError::MissingOption("subcommand")),
    };

    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().content(content))
        .await?;
    Ok(())
}
