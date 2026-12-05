use std::collections::HashMap;

use serenity::all::{
    ChannelType,
    CommandOptionType,
    CreateCommand,
    CreateCommandOption,
    EditInteractionResponse,
    GenericInteractionChannel,
    Permissions,
    ResolvedValue,
    Role,
};
use zayden_app::entitlement::Tier;
use zayden_core::{
    InvocationCtx,
    as_i64,
    as_u64,
    guild_command,
    optional_option,
    parse_options,
    server_tier,
};

use super::{can_manage, guild_id, subcommand};
use crate::error::{CountingError, Result};
use crate::saves;
use crate::settings::{self, Added, ChannelConfig, RulesPatch};
use crate::state::CountingState;

fn channel_option(required: bool) -> CreateCommandOption<'static> {
    CreateCommandOption::new(
        CommandOptionType::Channel,
        "channel",
        "Counting channel",
    )
    .required(required)
    .channel_types(vec![ChannelType::Text, ChannelType::News])
}

fn sub(
    name: &'static str,
    description: &'static str,
) -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::SubCommand, name, description)
}

pub(super) fn definition() -> CreateCommand<'static> {
    guild_command("counting-config", "Set up counting.")
        .default_member_permissions(Permissions::MANAGE_GUILD)
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommandGroup,
                "channel",
                "Manage counting channels.",
            )
            .add_sub_option(
                sub("add", "Make a channel a counting channel.")
                    .add_sub_option(channel_option(true)),
            )
            .add_sub_option(
                sub("remove", "Stop counting in a channel.")
                    .add_sub_option(channel_option(true)),
            )
            .add_sub_option(sub("list", "List counting channels.")),
        )
        .add_option(
            sub("rules", "Change a channel's rules.")
                .add_sub_option(channel_option(true))
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "consecutive",
                        "Counts a user must wait between their own",
                    )
                    .min_int_value(0)
                    .max_int_value(10),
                )
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::Boolean,
                    "talking",
                    "Allow chatting after the number",
                ))
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::Boolean,
                    "ignore-bots",
                    "Ignore messages from bots",
                ))
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::Boolean,
                    "math",
                    "Accept math expressions",
                )),
        )
        .add_option(
            sub("fail-role", "Give a role to whoever ruins the count.")
                .add_sub_option(channel_option(true))
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::Role,
                    "role",
                    "Role to give (omit to clear)",
                ))
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "minutes",
                        "Minutes before it is removed (0 keeps it)",
                    )
                    .min_int_value(0)
                    .max_int_value(43_200),
                ),
        )
        .add_option(
            sub("saves-cap", "Set how many saves the server can hold.")
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "cap",
                        "Saves (1-5)",
                    )
                    .required(true)
                    .min_int_value(1)
                    .max_int_value(5),
                ),
        )
}

const fn on_off(value: bool) -> &'static str {
    if value { "on" } else { "off" }
}

fn describe(config: &ChannelConfig) -> String {
    let role = config.fail_role_id.map_or_else(
        || "none".to_owned(),
        |id| format!("<@&{id}> for {} min", config.fail_role_secs / 60),
    );
    format!(
        "<#{}> — consecutive {}, talking {}, ignore bots {}, math {}, fail role {role}",
        config.channel_id,
        config.consecutive,
        on_off(config.talking),
        on_off(config.ignore_bots),
        on_off(config.math),
    )
}

fn channel_of(options: &mut HashMap<&str, ResolvedValue<'_>>) -> Result<i64> {
    optional_option::<&GenericInteractionChannel, _>(options, "channel")
        .map(|channel| as_i64(channel.id().get()))
        .ok_or(CountingError::MissingOption("channel"))
}

pub(super) async fn run(
    state: &CountingState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    if !can_manage(cx.interaction.member.as_ref().and_then(|m| m.permissions)) {
        return Err(CountingError::NotManager);
    }
    let (top, top_sub) = subcommand(cx.interaction.data.options())?;
    let (name, sub) =
        if top == "channel" { subcommand(top_sub)? } else { (top, top_sub) };
    cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

    let pool = &cx.app.db;
    let mut options = parse_options(sub);

    let content = match name {
        "add" => {
            let channel = channel_of(&mut options)?;
            let guild_id =
                cx.interaction.guild_id.ok_or(CountingError::GuildOnly)?;
            let tier =
                server_tier(&cx.ctx.http, &cx.app.entitlements, guild_id).await;
            let added =
                settings::add_channel(pool, guild, channel, tier >= Tier::Pro)
                    .await?;
            state.config.invalidate(channel).await;
            match added {
                Added::New => {
                    format!("Counting is on in <#{channel}>. Start from 1.")
                },
                Added::Reenabled => {
                    format!(
                        "Counting is back on in <#{channel}>. Its record was kept."
                    )
                },
                Added::AlreadyOn => {
                    format!("Counting is already on in <#{channel}>.")
                },
            }
        },
        "remove" => {
            let channel = channel_of(&mut options)?;
            if !settings::remove_channel(pool, guild, channel).await? {
                return Err(CountingError::NotCountingChannel);
            }
            state.config.invalidate(channel).await;
            format!("Counting is off in <#{channel}>. Its record is kept.")
        },
        "list" => {
            let configs = settings::list(pool, guild).await?;
            if configs.is_empty() {
                "No counting channels yet.".to_owned()
            } else {
                configs.iter().map(describe).collect::<Vec<_>>().join("\n")
            }
        },
        "rules" => {
            let channel = channel_of(&mut options)?;
            let patch = RulesPatch {
                consecutive: optional_option(&mut options, "consecutive"),
                talking: optional_option(&mut options, "talking"),
                ignore_bots: optional_option(&mut options, "ignore-bots"),
                math: optional_option(&mut options, "math"),
            };
            let config = settings::update_rules(pool, guild, channel, patch).await?;
            state.config.invalidate(channel).await;
            describe(&config)
        },
        "fail-role" => {
            let channel = channel_of(&mut options)?;
            let role: Option<&Role> = optional_option(&mut options, "role");
            let minutes: i64 = if role.is_some() {
                optional_option(&mut options, "minutes").unwrap_or(0)
            } else {
                0
            };
            if let Some(role) = role {
                let invoker = cx
                    .interaction
                    .member
                    .as_ref()
                    .and_then(|m| m.permissions)
                    .unwrap_or_else(Permissions::empty);
                if !invoker.intersects(
                    Permissions::MANAGE_ROLES | Permissions::ADMINISTRATOR,
                ) {
                    return Err(CountingError::NeedManageRoles);
                }
                if !settings::is_safe_fail_role(
                    as_u64(guild),
                    role.id.get(),
                    role.managed(),
                    role.permissions,
                ) {
                    return Err(CountingError::UnsafeFailRole);
                }
            }
            let role_id = role.map(|role| as_i64(role.id.get()));
            let config =
                settings::set_fail_role(pool, guild, channel, role_id, minutes)
                    .await?;
            state.config.invalidate(channel).await;
            describe(&config)
        },
        "saves-cap" => {
            let cap: i64 = optional_option(&mut options, "cap")
                .ok_or(CountingError::MissingOption("cap"))?;
            let updated = saves::set_cap(pool, guild, cap).await?;
            format!("The server can now hold {} saves.", updated.cap)
        },
        _ => return Err(CountingError::MissingOption("subcommand")),
    };

    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().content(content))
        .await?;
    Ok(())
}
