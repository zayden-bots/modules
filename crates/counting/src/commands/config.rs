use std::collections::HashMap;

use serenity::all::{
    ChannelId,
    ChannelType,
    CommandOptionType,
    CreateCommand,
    CreateCommandOption,
    EditInteractionResponse,
    GenericInteractionChannel,
    Http,
    Permissions,
    ResolvedValue,
    Role,
    WebhookId,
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
use crate::sequence::Sequence;
use crate::settings::{self, Added, ChannelConfig, RulesPatch, WebhookCreds};
use crate::state::CountingState;
use crate::store::{self, ChannelRow};
use crate::system::NumberSystem;
use crate::{engine, saves, webhook};

const COUNT_BOUND: i64 = 1_000_000_000_000;
const MESSAGE_CHARS: usize = 2000;
const BYPASS_SHOWN: usize = 5;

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

fn bounded_integer(
    name: &'static str,
    description: &'static str,
) -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::Integer, name, description)
        .min_int_value(-COUNT_BOUND)
        .max_int_value(COUNT_BOUND)
}

fn required_boolean(
    name: &'static str,
    description: &'static str,
) -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::Boolean, name, description)
        .required(true)
}

fn system_sub() -> CreateCommandOption<'static> {
    let mut system = CreateCommandOption::new(
        CommandOptionType::String,
        "system",
        "Number system",
    )
    .required(true);
    for kind in NumberSystem::ALL {
        system = system.add_string_choice(kind.label(), kind.as_db());
    }
    sub("system", "Change the number system.")
        .add_sub_option(channel_option(true))
        .add_sub_option(system)
}

fn sequence_sub() -> CreateCommandOption<'static> {
    let sequence =
        CreateCommandOption::new(CommandOptionType::String, "sequence", "Sequence")
            .required(true)
            .add_string_choice("Count by a step", "step")
            .add_string_choice("Primes", "primes")
            .add_string_choice("Squares", "squares")
            .add_string_choice("Triangular numbers", "triangular")
            .add_string_choice("Fibonacci", "fibonacci");
    sub("sequence", "Change the sequence.")
        .add_sub_option(channel_option(true))
        .add_sub_option(sequence)
        .add_sub_option(bounded_integer(
            "start",
            "First number (step only, default 1)",
        ))
        .add_sub_option(bounded_integer(
            "step",
            "Step; negative counts down (step only, default 1)",
        ))
}

fn role_sub(
    name: &'static str,
    description: &'static str,
) -> CreateCommandOption<'static> {
    sub(name, description).add_sub_option(channel_option(true)).add_sub_option(
        CreateCommandOption::new(CommandOptionType::Role, "role", "Role")
            .required(true),
    )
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
                ))
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::Boolean,
                    "render-math",
                    "Reply with an image of math counts (Zayden Pro)",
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
        .add_option(system_sub())
        .add_option(sequence_sub())
        .add_option(
            sub("set-count", "Set the last number counted.")
                .add_sub_option(channel_option(true))
                .add_sub_option(bounded_integer(
                    "value",
                    "Last number counted, as a plain number (omit to restart)",
                )),
        )
        .add_option(
            sub("checkpoint", "Make fails fall back to a checkpoint.")
                .add_sub_option(channel_option(true))
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "every",
                        "Counts between checkpoints (0 turns them off)",
                    )
                    .required(true)
                    .min_int_value(0)
                    .max_int_value(1_000_000),
                ),
        )
        .add_option(
            sub("cooldown", "Set the wait between a user's counts.")
                .add_sub_option(channel_option(true))
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "seconds",
                        "Seconds a user must wait (0 turns it off)",
                    )
                    .required(true)
                    .min_int_value(0)
                    .max_int_value(86_400),
                ),
        )
        .add_option(
            sub("delete-wrong", "Delete messages that aren't correct counts.")
                .add_sub_option(channel_option(true))
                .add_sub_option(required_boolean(
                    "enabled",
                    "Delete non-counts and wrong counts",
                )),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommandGroup,
                "bypass",
                "Roles that can chat by starting with !",
            )
            .add_sub_option(role_sub("add", "Let a role bypass counting."))
            .add_sub_option(role_sub("remove", "Stop a role bypassing counting.")),
        )
        .add_option(
            sub("webhook", "Repost counts through a webhook.")
                .add_sub_option(channel_option(true))
                .add_sub_option(required_boolean(
                    "enabled",
                    "Repost counts through a webhook (Pro)",
                )),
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
    let checkpoints = if config.checkpoint_every > 0 {
        format!("every {}", config.checkpoint_every)
    } else {
        "off".to_owned()
    };
    let cooldown = if config.cooldown_secs > 0 {
        format!("{}s", config.cooldown_secs)
    } else {
        "off".to_owned()
    };
    let bypass = if config.bypass_role_ids.is_empty() {
        "none".to_owned()
    } else {
        let shown = config
            .bypass_role_ids
            .iter()
            .take(BYPASS_SHOWN)
            .map(|id| format!("<@&{id}>"))
            .collect::<Vec<_>>()
            .join(" ");
        match config.bypass_role_ids.len().saturating_sub(BYPASS_SHOWN) {
            0 => shown,
            more => format!("{shown} +{more} more"),
        }
    };
    format!(
        "<#{}> — consecutive {}, talking {}, ignore bots {}, math {}, fail role {role}, system {}, {}, checkpoints {checkpoints}, cooldown {cooldown}, delete wrong {}, bypass roles {bypass}, webhook {}, render math {}",
        config.channel_id,
        config.consecutive,
        on_off(config.talking),
        on_off(config.ignore_bots),
        on_off(config.math),
        config.system.label(),
        config.sequence.describe(),
        on_off(config.delete_wrong),
        on_off(config.webhook),
        on_off(config.render_math),
    )
}

fn next_text(row: &ChannelRow) -> String {
    engine::expected(&row.state, row.rules)
        .map_or_else(|| "-".to_owned(), |n| row.system.format(n))
}

async fn toggle_webhook(
    cx: &InvocationCtx<'_>,
    guild: i64,
    channel: i64,
    enabled: bool,
) -> Result<ChannelConfig> {
    let pool = &cx.app.db;
    let http = &cx.ctx.http;
    if !enabled {
        let (config, old) = settings::disable_webhook(pool, guild, channel).await?;
        if let Some(old) = old {
            delete_discord_webhook(http, &old, "Counting webhook reposts off").await;
        }
        return Ok(config);
    }

    let guild_id = cx.interaction.guild_id.ok_or(CountingError::GuildOnly)?;
    let tier = server_tier(http, &cx.app.entitlements, guild_id).await;
    if tier < Tier::Pro {
        return Err(CountingError::WebhookNeedsPro);
    }
    if settings::stored_webhook(pool, guild, channel).await?.is_some() {
        let (config, _) =
            settings::enable_webhook(pool, guild, channel, None).await?;
        return Ok(config);
    }

    let (id, token) =
        match webhook::create(http, ChannelId::new(as_u64(channel))).await {
            Ok(created) => created,
            Err(error) => {
                let code = webhook::status(&error);
                tracing::debug!(status = ?code, "counting webhook create failed");
                return Err(if code == Some(403) {
                    CountingError::NeedManageWebhooks
                } else {
                    CountingError::WebhookCreateFailed
                });
            },
        };
    let (config, inserted) = settings::enable_webhook(
        pool,
        guild,
        channel,
        Some((as_i64(id.get()), token.expose_secret())),
    )
    .await?;
    if !inserted {
        let duplicate = WebhookCreds { id: as_i64(id.get()), token };
        delete_discord_webhook(http, &duplicate, "Duplicate counting webhook").await;
    }
    Ok(config)
}

async fn delete_discord_webhook(http: &Http, creds: &WebhookCreds, reason: &str) {
    if let Err(error) = http
        .delete_webhook_with_token(
            WebhookId::new(as_u64(creds.id)),
            creds.token.expose_secret(),
            Some(reason),
        )
        .await
    {
        tracing::debug!(status = ?webhook::status(&error), "counting webhook delete failed");
    }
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
    let (group, name, sub) = if top == "channel" || top == "bypass" {
        let (name, sub) = subcommand(top_sub)?;
        (Some(top), name, sub)
    } else {
        (None, top, top_sub)
    };
    cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

    let pool = &cx.app.db;
    let mut options = parse_options(sub);

    let content = match (group, name) {
        (Some("channel"), "add") => {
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
        (Some("channel"), "remove") => {
            let channel = channel_of(&mut options)?;
            if !settings::remove_channel(pool, guild, channel).await? {
                return Err(CountingError::NotCountingChannel);
            }
            if let Some(old) = settings::take_webhook(pool, channel).await? {
                delete_discord_webhook(&cx.ctx.http, &old, "Counting turned off")
                    .await;
            }
            state.webhook_backoff.invalidate(&channel);
            state.config.invalidate(channel).await;
            format!("Counting is off in <#{channel}>. Its record is kept.")
        },
        (Some("channel"), "list") => {
            let configs = settings::list(pool, guild).await?;
            if configs.is_empty() {
                "No counting channels yet.".to_owned()
            } else {
                configs.iter().map(describe).collect::<Vec<_>>().join("\n")
            }
        },
        (None, "rules") => {
            let channel = channel_of(&mut options)?;
            let patch = RulesPatch {
                consecutive: optional_option(&mut options, "consecutive"),
                talking: optional_option(&mut options, "talking"),
                ignore_bots: optional_option(&mut options, "ignore-bots"),
                math: optional_option(&mut options, "math"),
                render_math: optional_option(&mut options, "render-math"),
                ..RulesPatch::default()
            };
            let config = settings::update_rules(pool, guild, channel, patch).await?;
            state.config.invalidate(channel).await;
            describe(&config)
        },
        (None, "fail-role") => {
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
        (None, "saves-cap") => {
            let cap: i64 = optional_option(&mut options, "cap")
                .ok_or(CountingError::MissingOption("cap"))?;
            let updated = saves::set_cap(pool, guild, cap).await?;
            format!("The server can now hold {} saves.", updated.cap)
        },
        (None, "system") => {
            let channel = channel_of(&mut options)?;
            let system = optional_option::<&str, _>(&mut options, "system")
                .and_then(NumberSystem::from_db)
                .ok_or(CountingError::MissingOption("system"))?;
            let row =
                store::set_mode(pool, guild, channel, Some(system), None).await?;
            state.config.invalidate(channel).await;
            format!(
                "<#{channel}> now counts in {}. The run was reset; the next number is **{}**.",
                system.label(),
                next_text(&row)
            )
        },
        (None, "sequence") => {
            let channel = channel_of(&mut options)?;
            let kind = optional_option::<&str, _>(&mut options, "sequence")
                .ok_or(CountingError::MissingOption("sequence"))?;
            let start: Option<i64> = optional_option(&mut options, "start");
            let step: Option<i64> = optional_option(&mut options, "step");
            let sequence =
                Sequence::from_db(kind, start.unwrap_or(1), step.unwrap_or(1))
                    .ok_or(CountingError::MissingOption("sequence"))?;
            let row =
                store::set_mode(pool, guild, channel, None, Some(sequence)).await?;
            state.config.invalidate(channel).await;
            format!(
                "<#{channel}> now uses: {}. The run was reset; the next number is **{}**.",
                sequence.describe(),
                next_text(&row)
            )
        },
        (None, "set-count") => {
            let channel = channel_of(&mut options)?;
            let value: Option<i64> = optional_option(&mut options, "value");
            let row = store::set_count(pool, guild, channel, value).await?;
            state.config.invalidate(channel).await;
            format!(
                "<#{channel}> is set. The next number is **{}**.",
                next_text(&row)
            )
        },
        (None, "checkpoint") => {
            let channel = channel_of(&mut options)?;
            let patch = RulesPatch {
                checkpoint_every: optional_option(&mut options, "every"),
                ..RulesPatch::default()
            };
            let config = settings::update_rules(pool, guild, channel, patch).await?;
            state.config.invalidate(channel).await;
            describe(&config)
        },
        (None, "cooldown") => {
            let channel = channel_of(&mut options)?;
            let patch = RulesPatch {
                cooldown_secs: optional_option(&mut options, "seconds"),
                ..RulesPatch::default()
            };
            let config = settings::update_rules(pool, guild, channel, patch).await?;
            state.config.invalidate(channel).await;
            describe(&config)
        },
        (None, "delete-wrong") => {
            let channel = channel_of(&mut options)?;
            let patch = RulesPatch {
                delete_wrong: optional_option(&mut options, "enabled"),
                ..RulesPatch::default()
            };
            let config = settings::update_rules(pool, guild, channel, patch).await?;
            state.config.invalidate(channel).await;
            describe(&config)
        },
        (Some("bypass"), action @ ("add" | "remove")) => {
            let channel = channel_of(&mut options)?;
            let role = optional_option::<&Role, _>(&mut options, "role")
                .ok_or(CountingError::MissingOption("role"))?;
            let role_id = as_i64(role.id.get());
            let config = if action == "add" {
                settings::add_bypass_role(pool, guild, channel, role_id).await?
            } else {
                settings::remove_bypass_role(pool, guild, channel, role_id).await?
            };
            state.config.invalidate(channel).await;
            describe(&config)
        },
        (None, "webhook") => {
            let channel = channel_of(&mut options)?;
            let enabled: bool = optional_option(&mut options, "enabled")
                .ok_or(CountingError::MissingOption("enabled"))?;
            let config = toggle_webhook(cx, guild, channel, enabled).await;
            state.webhook_backoff.invalidate(&channel);
            state.config.invalidate(channel).await;
            describe(&config?)
        },
        _ => return Err(CountingError::MissingOption("subcommand")),
    };
    let content: String = content.chars().take(MESSAGE_CHARS).collect();

    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().content(content))
        .await?;
    Ok(())
}
