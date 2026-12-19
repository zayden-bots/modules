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
    MessageId,
    Permissions,
    ResolvedValue,
    Role,
    WebhookId,
};
use zayden_app::entitlement::{Feature, Tier};
use zayden_core::{
    InvocationCtx,
    StaffLevel,
    as_i64,
    as_u64,
    can_manage_roles,
    feature_tier,
    guild_command,
    guild_owner,
    is_safe_role,
    is_staff,
    optional_option,
    parse_options,
};

use super::{guild_id, subcommand};
use crate::automation::{
    self,
    Action,
    FREE_RULES,
    MAX_RULE_N,
    MAX_SET_COUNT,
    PRO_RULES,
    Rule,
    Trigger,
    action_text,
    pattern_preview,
    trigger_text,
};
use crate::error::{CountingError, PatternError, Result, RuleError};
use crate::pattern::Pattern;
use crate::sequence::Sequence;
use crate::settings::{
    self,
    Added,
    ChannelConfig,
    RulesPatch,
    TimeoutRole,
    UniqueRoleKind,
    WebhookCreds,
};
use crate::state::CountingState;
use crate::store::{self, ChannelRow};
use crate::system::NumberSystem;
use crate::{
    automation_store,
    engine,
    filter,
    lock,
    roles,
    saves,
    sync,
    tasks,
    webhook,
};

const COUNT_BOUND: i64 = 1_000_000_000_000;
const MESSAGE_CHARS: usize = 2000;
const BYPASS_SHOWN: usize = 5;
const MAX_PATTERN_CHARS_U16: u16 = 200;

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
            "First number (step only, default 1) (Decimals: tenths, 15 = 1.5; Time: seconds)",
        ))
        .add_sub_option(bounded_integer(
            "step",
            "Step; negative counts down (step only, default 1) (Decimals: tenths, 15 = 1.5; Time: seconds)",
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
                ))
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::Boolean,
                    "topic",
                    "Keep the channel topic updated with the next number",
                ))
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::Boolean,
                    "easter-eggs",
                    "React to fun numbers like 69 and 1000",
                ))
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::Boolean,
                    "global",
                    "Show this channel on global leaderboards",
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
                    "Last number counted, as a plain number (omit to restart) (Decimals: tenths, 15 = 1.5; Time: seconds)",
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
        .add_option(rule_group())
        .add_option(filter_group())
        .add_option(
            sub("goal", "Set a count goal for a channel.")
                .add_sub_option(channel_option(true))
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "count",
                        "Count number to reach (omit to clear)",
                    )
                    .min_int_value(1)
                    .max_int_value(COUNT_BOUND),
                ),
        )
        .add_option(optional_role_sub(
            "last-counter-role",
            "Give a role to whoever counted last.",
        ))
        .add_option(optional_role_sub(
            "ruiner-role",
            "Give a role to whoever ruined the count last.",
        ))
        .add_option(
            optional_role_sub(
                "timeout-role",
                "Give a role to users who keep ruining the count.",
            )
            .add_sub_option(minutes_option(
                "fails",
                "Ruins that trigger it (default 3)",
                50,
            ))
            .add_sub_option(minutes_option(
                "window-minutes",
                "Minutes the ruins must fall within (default 1440)",
                43_200,
            ))
            .add_sub_option(minutes_option(
                "minutes",
                "Minutes the role is kept (default 60)",
                43_200,
            )),
        )
        .add_option(
            sub("unlock", "Reopen a channel locked by a counting rule.")
                .add_sub_option(channel_option(true)),
        )
        .add_option(
            sub("liveboard", "Keep a live scoreboard message updated (Pro).")
                .add_sub_option(channel_option(true))
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Channel,
                        "target",
                        "Where to post it (omit to remove)",
                    )
                    .channel_types(vec![ChannelType::Text, ChannelType::News]),
                ),
        )
        .add_option(position_role_group())
}

fn position_role_group() -> CreateCommandOption<'static> {
    CreateCommandOption::new(
        CommandOptionType::SubCommandGroup,
        "position-role",
        "Give roles to the top counters (Pro).",
    )
    .add_sub_option(
        role_sub("add", "Give a role to the top N counters.").add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "top",
                "How many top counters get it (1-25)",
            )
            .required(true)
            .min_int_value(1)
            .max_int_value(25),
        ),
    )
    .add_sub_option(role_sub("remove", "Stop managing a position role."))
    .add_sub_option(
        sub("list", "List a channel's position roles.")
            .add_sub_option(channel_option(true)),
    )
}

fn optional_role_sub(
    name: &'static str,
    description: &'static str,
) -> CreateCommandOption<'static> {
    sub(name, description).add_sub_option(channel_option(true)).add_sub_option(
        CreateCommandOption::new(
            CommandOptionType::Role,
            "role",
            "Role (omit to clear)",
        ),
    )
}

fn minutes_option(
    name: &'static str,
    description: &'static str,
    max: i64,
) -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::Integer, name, description)
        .min_int_value(1)
        .max_int_value(max)
}

fn filter_group() -> CreateCommandOption<'static> {
    CreateCommandOption::new(
        CommandOptionType::SubCommandGroup,
        "filter",
        "Delete messages that match a pattern",
    )
    .add_sub_option(
        sub("add", "Delete messages that match a pattern.")
            .add_sub_option(channel_option(true))
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "pattern",
                    "Regex; messages matching it are deleted",
                )
                .required(true)
                .max_length(MAX_PATTERN_CHARS_U16),
            ),
    )
    .add_sub_option(
        sub("list", "List a channel's filters.")
            .add_sub_option(channel_option(true)),
    )
    .add_sub_option(
        sub("remove", "Remove a filter.")
            .add_sub_option(channel_option(true))
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "id",
                    "Filter id",
                )
                .required(true)
                .min_int_value(1),
            ),
    )
}

fn rule_group() -> CreateCommandOption<'static> {
    let trigger = CreateCommandOption::new(
        CommandOptionType::String,
        "trigger",
        "When it fires",
    )
    .required(true)
    .add_string_choice("Every N counts", "each")
    .add_string_choice("At count #N", "at")
    .add_string_choice("Every count from #N", "at_least")
    .add_string_choice("When a user reaches N correct counts", "score")
    .add_string_choice("When the count is ruined", "fail")
    .add_string_choice("When a count matches a pattern", "regex");
    let action = CreateCommandOption::new(
        CommandOptionType::String,
        "action",
        "What it does",
    )
    .required(true)
    .add_string_choice("Give a role", "add_role")
    .add_string_choice("Remove a role", "remove_role")
    .add_string_choice("Move a role to the counter", "unique_role")
    .add_string_choice("Pin the count", "pin")
    .add_string_choice("Send a message", "message")
    .add_string_choice("React with an emoji", "react")
    .add_string_choice("Lock the channel", "lock")
    .add_string_choice("Set the count", "set_count");
    CreateCommandOption::new(
        CommandOptionType::SubCommandGroup,
        "rule",
        "Automatic actions on counts.",
    )
    .add_sub_option(
        sub("add", "Add a counting rule.")
            .add_sub_option(channel_option(true))
            .add_sub_option(trigger)
            .add_sub_option(action)
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "n",
                    "Count number, interval or score (not needed for fail)",
                )
                .min_int_value(1)
                .max_int_value(MAX_RULE_N),
            )
            .add_sub_option(CreateCommandOption::new(
                CommandOptionType::Role,
                "role",
                "Role for role actions",
            ))
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "text",
                    "Message ({user} {channel} {count} {idx} {next}) or emoji",
                )
                .max_length(500),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "pattern",
                    "Regex for the pattern trigger",
                )
                .max_length(MAX_PATTERN_CHARS_U16),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "value",
                    "Count to set for the set-count action",
                )
                .min_int_value(0)
                .max_int_value(MAX_SET_COUNT),
            ),
    )
    .add_sub_option(
        sub("list", "List a channel's rules.").add_sub_option(channel_option(true)),
    )
    .add_sub_option(
        sub("remove", "Remove a rule.")
            .add_sub_option(channel_option(true))
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "id",
                    "Rule id",
                )
                .required(true)
                .min_int_value(1),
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
    let goal = config
        .goal
        .map_or_else(|| "none".to_owned(), |goal| format!("count #{goal}"));
    let mention = |role: Option<i64>| {
        role.map_or_else(|| "none".to_owned(), |id| format!("<@&{id}>"))
    };
    let timeout = config.timeout.map_or_else(
        || "none".to_owned(),
        |timeout| {
            format!(
                "<@&{}> after {} ruins in {} min, for {} min",
                timeout.role_id,
                timeout.fails,
                timeout.window_secs / 60,
                timeout.secs / 60
            )
        },
    );
    format!(
        "<#{}> — consecutive {}, talking {}, ignore bots {}, math {}, fail role {role}, system {}, {}, checkpoints {checkpoints}, cooldown {cooldown}, delete wrong {}, bypass roles {bypass}, webhook {}, render math {}, goal {goal}, topic {}, easter eggs {}, global boards {}, last counter role {}, ruiner role {}, timeout role {timeout}",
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
        on_off(config.topic),
        on_off(config.easter_eggs),
        if config.global_listed { "listed" } else { "hidden" },
        mention(config.last_counter_role_id),
        mention(config.ruiner_role_id),
    )
}

fn rule_text(rule: &Rule) -> String {
    format!(
        "`{}` {} → {}",
        rule.id,
        trigger_text(&rule.trigger),
        action_text(&rule.action, &|role| format!("<@&{role}>"))
    )
}

async fn check_role(cx: &InvocationCtx<'_>, guild: i64, role: &Role) -> Result<()> {
    if !can_manage_roles(cx.interaction.member.as_ref().and_then(|m| m.permissions))
    {
        return Err(CountingError::NeedManageRoles);
    }
    if !is_safe_role(as_u64(guild), role.id.get(), role.managed(), role.permissions)
    {
        return Err(CountingError::UnsafeFailRole);
    }
    let guild_id = cx.interaction.guild_id.ok_or(CountingError::GuildOnly)?;
    let invoker =
        cx.interaction.member.as_deref().ok_or(CountingError::GuildOnly)?;
    let http = &cx.ctx.http;
    let owner = guild_owner(http, guild_id).await?;
    if !roles::assignable(http, guild_id, cx.me.user_id, invoker, role, owner)
        .await?
    {
        return Err(CountingError::RoleTooHigh);
    }
    Ok(())
}

async fn rule_limit(cx: &InvocationCtx<'_>) -> Result<usize> {
    let guild_id = cx.interaction.guild_id.ok_or(CountingError::GuildOnly)?;
    let tier = feature_tier(
        &cx.ctx.http,
        &cx.app.entitlements,
        Feature::Counting,
        cx.interaction.user.id,
        Some(guild_id),
    )
    .await;
    Ok(if tier >= Tier::Pro { PRO_RULES } else { FREE_RULES })
}

async fn refresh_topic(cx: &InvocationCtx<'_>, guild: i64, channel: i64) {
    let queued = tasks::ensure_topic_now(
        &cx.app.db,
        cx.me.application_i64(),
        as_u64(guild),
        as_u64(channel),
    )
    .await;
    if let Err(error) = queued {
        tracing::warn!(?error, "counting topic refresh failed");
    }
}

async fn require_pro(
    cx: &InvocationCtx<'_>,
    otherwise: CountingError,
) -> Result<()> {
    let guild_id = cx.interaction.guild_id.ok_or(CountingError::GuildOnly)?;
    let tier = feature_tier(
        &cx.ctx.http,
        &cx.app.entitlements,
        Feature::Counting,
        cx.interaction.user.id,
        Some(guild_id),
    )
    .await;
    if tier >= Tier::Pro { Ok(()) } else { Err(otherwise) }
}

async fn queue_sync(
    state: &CountingState,
    cx: &InvocationCtx<'_>,
    guild: i64,
    channel: i64,
) {
    let queued = tasks::ensure_sync(
        state,
        &cx.app.db,
        cx.me.application_i64(),
        as_u64(guild),
        as_u64(channel),
    )
    .await;
    if let Err(error) = queued {
        tracing::warn!(?error, "counting sync queue failed");
    }
}

async fn liveboard(
    state: &CountingState,
    cx: &InvocationCtx<'_>,
    guild: i64,
    options: &mut HashMap<&str, ResolvedValue<'_>>,
) -> Result<String> {
    let channel = channel_of(options)?;
    let pool = &cx.app.db;
    let http = &cx.ctx.http;
    let target = optional_option::<&GenericInteractionChannel, _>(options, "target")
        .map(|target| as_i64(target.id().get()));
    let Some(target) = target else {
        let old = automation_store::delete_liveboard(pool, guild, channel).await?;
        state.automation.invalidate(channel).await;
        return Ok(match old {
            Some(old) => {
                delete_board_message(http, old).await;
                format!("The liveboard for <#{channel}> was removed.")
            },
            None => format!("<#{channel}> has no liveboard."),
        });
    };
    require_pro(cx, CountingError::LiveboardNeedsPro).await?;
    let old =
        automation_store::upsert_liveboard(pool, guild, channel, target).await?;
    state.automation.invalidate(channel).await;
    if let Some(old) = old.filter(|old| old.target_channel_id != target) {
        delete_board_message(http, old).await;
    }
    let board = automation_store::liveboard(pool, channel)
        .await?
        .ok_or(CountingError::NotCountingChannel)?;
    match sync::publish_liveboard(http, pool, guild, channel, board).await? {
        sync::Published::Done => {},
        sync::Published::Forbidden => return Err(CountingError::LiveboardNoAccess),
    }
    queue_sync(state, cx, guild, channel).await;
    Ok(format!("The liveboard for <#{channel}> is now in <#{target}>."))
}

async fn delete_board_message(http: &Http, board: automation_store::Liveboard) {
    let Some(message) = board.message_id else {
        return;
    };
    let deleted = ChannelId::new(as_u64(board.target_channel_id))
        .widen()
        .delete_message(http, MessageId::new(as_u64(message)))
        .await;
    if let Err(error) = deleted {
        tracing::debug!(status = ?webhook::status(&error), "counting liveboard delete failed");
    }
}

async fn add_rule(
    state: &CountingState,
    cx: &InvocationCtx<'_>,
    guild: i64,
    options: &mut HashMap<&str, ResolvedValue<'_>>,
) -> Result<String> {
    let channel = channel_of(options)?;
    let trigger_kind = optional_option::<&str, _>(options, "trigger")
        .ok_or(CountingError::MissingOption("trigger"))?;
    let action_kind = optional_option::<&str, _>(options, "action")
        .ok_or(CountingError::MissingOption("action"))?;
    let n: Option<i64> = optional_option(options, "n");
    let role: Option<&Role> = optional_option(options, "role");
    let text: Option<&str> = optional_option(options, "text");

    let pattern: Option<&str> = optional_option(options, "pattern");
    let value: Option<i64> = optional_option(options, "value");

    let trigger = match trigger_kind {
        "fail" => Trigger::Fail,
        "regex" => Trigger::Regex(
            Pattern::new(pattern.ok_or(CountingError::InvalidRule(
                RuleError::Pattern(PatternError::Empty),
            ))?)
            .map_err(|e| CountingError::InvalidRule(RuleError::Pattern(e)))?,
        ),
        _ => Trigger::from_db(
            trigger_kind,
            n.ok_or(CountingError::RuleMissing("n"))?,
            None,
        )
        .ok_or(CountingError::MissingOption("trigger"))?,
    };
    let role = if matches!(action_kind, "add_role" | "remove_role" | "unique_role") {
        Some(role.ok_or(CountingError::RuleMissing("role"))?)
    } else {
        None
    };
    let content = match action_kind {
        "message" => {
            Some(text.ok_or(CountingError::RuleMissing("text"))?.to_owned())
        },
        "react" => {
            Some(text.ok_or(CountingError::RuleMissing("text"))?.trim().to_owned())
        },
        _ => None,
    };
    let action = Action::from_db(
        action_kind,
        role.map(|role| as_i64(role.id.get())),
        content,
        value,
    )
    .ok_or(CountingError::MissingOption("action"))?;
    if action_kind == "set_count" && value.is_none() {
        return Err(CountingError::InvalidRule(RuleError::BadTarget));
    }
    automation::validate(&trigger, &action)?;
    if let Action::SetCount(target) = &action
        && let Some(config) = state.config.get(&cx.app.db, channel).await?
    {
        engine::set_count_target(config.system, config.sequence, *target)?;
    }
    if let Some(role) = role {
        check_role(cx, guild, role).await?;
    }
    let limit = rule_limit(cx).await?;
    let id = automation_store::add_rule(
        &cx.app.db, guild, channel, &trigger, &action, limit,
    )
    .await?;
    state.automation.invalidate(channel).await;
    let rule = Rule { id, trigger, action };
    let mut reply = format!("Rule added to <#{channel}>: {}", rule_text(&rule));
    if rule.action == Action::Lock {
        reply.push_str("\nUse /counting-config unlock to reopen it.");
    }
    Ok(reply)
}

async fn unlock(cx: &InvocationCtx<'_>, channel: i64) -> Result<String> {
    let guild_id = cx.interaction.guild_id.ok_or(CountingError::GuildOnly)?;
    let owned = store::channel(&cx.app.db, channel)
        .await?
        .is_some_and(|row| row.guild_id == as_i64(guild_id.get()));
    if !owned {
        return Err(CountingError::NotCountingChannel);
    }
    let unlocked = lock::unlock(
        &cx.ctx.http,
        guild_id,
        ChannelId::new(as_u64(channel)),
        "Counting unlock",
    )
    .await;
    match unlocked {
        Ok(true) => Ok(format!("<#{channel}> is open again.")),
        Ok(false) => Ok(format!("<#{channel}> wasn't locked.")),
        Err(CountingError::Discord(error))
            if webhook::status(&error) == Some(403) =>
        {
            Err(CountingError::NeedManagePermissions)
        },
        Err(error) => Err(error),
    }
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
    let tier = feature_tier(
        http,
        &cx.app.entitlements,
        Feature::Counting,
        cx.interaction.user.id,
        Some(guild_id),
    )
    .await;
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
    if !is_staff(
        cx.interaction.member.as_ref().and_then(|m| m.permissions),
        StaffLevel::Manager,
    ) {
        return Err(CountingError::NotManager);
    }
    let (top, top_sub) = subcommand(cx.interaction.data.options())?;
    let (group, name, sub) =
        if matches!(top, "channel" | "bypass" | "rule" | "filter" | "position-role")
        {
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
            let tier = feature_tier(
                &cx.ctx.http,
                &cx.app.entitlements,
                Feature::Counting,
                cx.interaction.user.id,
                Some(guild_id),
            )
            .await;
            let added = settings::add_channel(
                pool,
                cx.me.slot,
                guild,
                channel,
                tier >= Tier::Pro,
            )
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
                topic: optional_option(&mut options, "topic"),
                easter_eggs: optional_option(&mut options, "easter-eggs"),
                global_listed: optional_option(&mut options, "global"),
                ..RulesPatch::default()
            };
            let config = settings::update_rules(pool, guild, channel, patch).await?;
            state.config.invalidate(channel).await;
            if patch.global_listed.is_some() {
                state.global_pages.invalidate_all();
            }
            if patch.topic == Some(true) {
                refresh_topic(cx, guild, channel).await;
            }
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
                check_role(cx, guild, role).await?;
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
            let updated = saves::set_cap(pool, cx.me.slot, guild, cap).await?;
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
        (Some("filter"), "add") => {
            let channel = channel_of(&mut options)?;
            let pattern: &str = optional_option(&mut options, "pattern")
                .ok_or(CountingError::MissingOption("pattern"))?;
            let filter = filter::add(pool, guild, channel, pattern).await?;
            state.filters.invalidate(channel).await;
            format!(
                "Filter `{}` added. Messages matching it are deleted and never counted.",
                filter.id
            )
        },
        (Some("filter"), "list") => {
            let channel = channel_of(&mut options)?;
            let filters = filter::list(pool, guild, channel).await?;
            if filters.is_empty() {
                "No filters.".to_owned()
            } else {
                filters
                    .iter()
                    .map(|filter| {
                        format!(
                            "`{}` `{}`",
                            filter.id,
                            pattern_preview(filter.pattern.as_str())
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        },
        (Some("filter"), "remove") => {
            let channel = channel_of(&mut options)?;
            let id: i64 = optional_option(&mut options, "id")
                .ok_or(CountingError::MissingOption("id"))?;
            if !filter::remove(pool, guild, channel, id).await? {
                return Err(CountingError::FilterNotFound);
            }
            state.filters.invalidate(channel).await;
            format!("Filter `{id}` removed from <#{channel}>.")
        },
        (Some("rule"), "add") => add_rule(state, cx, guild, &mut options).await?,
        (Some("rule"), "list") => {
            let channel = channel_of(&mut options)?;
            let rules = automation_store::list_rules(pool, guild, channel).await?;
            if rules.is_empty() {
                format!("<#{channel}> has no rules.")
            } else {
                let limit = rule_limit(cx).await?;
                let mut lines = vec![format!("Rules for <#{channel}>:")];
                lines.extend(rules.iter().map(rule_text));
                if rules.len() > limit {
                    lines.push(format!(
                        "Only the first {limit} rules run on this server's plan."
                    ));
                }
                lines.join("\n")
            }
        },
        (Some("rule"), "remove") => {
            let channel = channel_of(&mut options)?;
            let id: i64 = optional_option(&mut options, "id")
                .ok_or(CountingError::MissingOption("id"))?;
            if !automation_store::remove_rule(pool, guild, channel, id).await? {
                return Err(CountingError::RuleNotFound);
            }
            state.automation.invalidate(channel).await;
            format!("Rule `{id}` removed from <#{channel}>.")
        },
        (None, "goal") => {
            let channel = channel_of(&mut options)?;
            let goal: Option<i64> = optional_option(&mut options, "count");
            let config = settings::set_goal(pool, guild, channel, goal).await?;
            state.config.invalidate(channel).await;
            if config.topic {
                refresh_topic(cx, guild, channel).await;
            }
            goal.map_or_else(
                || format!("The goal for <#{channel}> was cleared."),
                |goal| format!("🎯 The goal for <#{channel}> is count #{goal}."),
            )
        },
        (None, which @ ("last-counter-role" | "ruiner-role")) => {
            let channel = channel_of(&mut options)?;
            let role: Option<&Role> = optional_option(&mut options, "role");
            if let Some(role) = role {
                check_role(cx, guild, role).await?;
            }
            let kind = if which == "last-counter-role" {
                UniqueRoleKind::LastCounter
            } else {
                UniqueRoleKind::Ruiner
            };
            let role_id = role.map(|role| as_i64(role.id.get()));
            let config =
                settings::set_unique_role(pool, guild, channel, kind, role_id)
                    .await?;
            state.config.invalidate(channel).await;
            describe(&config)
        },
        (None, "timeout-role") => {
            let channel = channel_of(&mut options)?;
            let role: Option<&Role> = optional_option(&mut options, "role");
            let fails: i64 = optional_option(&mut options, "fails").unwrap_or(3);
            let window: i64 =
                optional_option(&mut options, "window-minutes").unwrap_or(1440);
            let minutes: i64 =
                optional_option(&mut options, "minutes").unwrap_or(60);
            let timeout = match role {
                Some(role) => {
                    check_role(cx, guild, role).await?;
                    let to_secs = |minutes: i64| {
                        i32::try_from(minutes)
                            .ok()
                            .and_then(|minutes| minutes.checked_mul(60))
                            .ok_or(CountingError::InvalidTimeoutRole)
                    };
                    Some(TimeoutRole {
                        role_id: as_i64(role.id.get()),
                        fails: i16::try_from(fails)
                            .ok()
                            .ok_or(CountingError::InvalidTimeoutRole)?,
                        window_secs: to_secs(window)?,
                        secs: to_secs(minutes)?,
                    })
                },
                None => None,
            };
            let config =
                settings::set_timeout_role(pool, guild, channel, timeout).await?;
            state.config.invalidate(channel).await;
            describe(&config)
        },
        (None, "unlock") => {
            let channel = channel_of(&mut options)?;
            unlock(cx, channel).await?
        },
        (None, "liveboard") => liveboard(state, cx, guild, &mut options).await?,
        (Some("position-role"), "add") => {
            let channel = channel_of(&mut options)?;
            let role = optional_option::<&Role, _>(&mut options, "role")
                .ok_or(CountingError::MissingOption("role"))?;
            let top: i64 = optional_option(&mut options, "top")
                .ok_or(CountingError::MissingOption("top"))?;
            let top = i16::try_from(top.clamp(1, 25))
                .ok()
                .ok_or(CountingError::MissingOption("top"))?;
            require_pro(cx, CountingError::PositionRolesNeedPro).await?;
            check_role(cx, guild, role).await?;
            automation_store::add_position_role(
                pool,
                guild,
                channel,
                as_i64(role.id.get()),
                top,
            )
            .await?;
            state.automation.invalidate(channel).await;
            queue_sync(state, cx, guild, channel).await;
            format!(
                "<@&{}> will go to the top {top} counters in <#{channel}>.",
                role.id.get()
            )
        },
        (Some("position-role"), "remove") => {
            let channel = channel_of(&mut options)?;
            let role = optional_option::<&Role, _>(&mut options, "role")
                .ok_or(CountingError::MissingOption("role"))?;
            let role_id = as_i64(role.id.get());
            if !automation_store::remove_position_role(pool, guild, channel, role_id)
                .await?
            {
                return Err(CountingError::RuleNotFound);
            }
            state.automation.invalidate(channel).await;
            format!(
                "<@&{}> is no longer a position role in <#{channel}>.",
                role.id.get()
            )
        },
        (Some("position-role"), "list") => {
            let channel = channel_of(&mut options)?;
            let roles =
                automation_store::list_position_roles(pool, guild, channel).await?;
            if roles.is_empty() {
                format!("<#{channel}> has no position roles.")
            } else {
                let mut lines = vec![format!("Position roles for <#{channel}>:")];
                lines.extend(roles.iter().map(|role| {
                    format!("<@&{}> → top {}", role.role_id, role.top_n)
                }));
                lines.join("\n")
            }
        },
        _ => return Err(CountingError::MissingOption("subcommand")),
    };
    let content: String = content.chars().take(MESSAGE_CHARS).collect();

    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().content(content))
        .await?;
    Ok(())
}
