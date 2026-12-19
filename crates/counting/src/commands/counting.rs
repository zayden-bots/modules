use contracts::Wallet;
use serenity::all::{
    ChannelType,
    Colour,
    CommandOptionType,
    CreateAllowedMentions,
    CreateCommand,
    CreateCommandOption,
    CreateEmbed,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    GenericInteractionChannel,
};
use zayden_app::entitlement::{Feature, Tier};
use zayden_core::capability::Scope as CapScope;
use zayden_core::{
    ComponentCtx,
    InvocationCtx,
    SubCommandOptions,
    as_i64,
    feature_tier,
    guild_command,
    optional_option,
    parse_options,
    reply,
    update,
};

use super::{guild_id, subcommand};
use crate::automation::{MAX_RULE_N, Notification, NotifyMode};
use crate::engine::{
    self,
    PERSONAL_CAP_QUARTERS,
    QUARTERS_PER_SAVE,
    SAVE_PRICE_COINS,
    format_saves,
};
use crate::error::{CountingError, Result};
use crate::global::{self, GlobalStatus};
use crate::leaderboard::{self, Board, Period, Scope};
use crate::state::CountingState;
use crate::store::{self, ChannelRow};
use crate::{automation_store, saves, settings, stats};

const NOTIFY_LIST_CHARS: usize = 2000;

fn counting_channel_option(required: bool) -> CreateCommandOption<'static> {
    CreateCommandOption::new(
        CommandOptionType::Channel,
        "channel",
        "Counting channel",
    )
    .required(required)
    .channel_types(vec![ChannelType::Text, ChannelType::News])
}

fn notify_group() -> CreateCommandOption<'static> {
    let mode = CreateCommandOption::new(
        CommandOptionType::String,
        "mode",
        "When to notify",
    )
    .required(true)
    .add_string_choice("At a count number", "at")
    .add_string_choice("Every N counts", "each");
    CreateCommandOption::new(
        CommandOptionType::SubCommandGroup,
        "notify",
        "Get a DM when a channel reaches a count.",
    )
    .add_sub_option(
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "add",
            "Get a DM at a count.",
        )
        .add_sub_option(counting_channel_option(true))
        .add_sub_option(mode)
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "n",
                "Count number or interval",
            )
            .required(true)
            .min_int_value(1)
            .max_int_value(MAX_RULE_N),
        ),
    )
    .add_sub_option(CreateCommandOption::new(
        CommandOptionType::SubCommand,
        "list",
        "List your counting notifications here.",
    ))
    .add_sub_option(
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "remove",
            "Remove a counting notification.",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "id",
                "Notification id",
            )
            .required(true)
            .min_int_value(1),
        ),
    )
}

fn mode_text(mode: NotifyMode, n: i64) -> String {
    match mode {
        NotifyMode::At => format!("at count #{n}"),
        NotifyMode::Each => format!("every {n} counts"),
    }
}

fn notification_line(channel_id: i64, notification: &Notification) -> String {
    format!(
        "`{}` <#{channel_id}> {}",
        notification.id,
        mode_text(notification.mode, notification.n)
    )
}

async fn reply_ephemeral(cx: &InvocationCtx<'_>, content: String) -> Result<()> {
    let message = CreateInteractionResponseMessage::new()
        .content(content)
        .ephemeral(true)
        .allowed_mentions(CreateAllowedMentions::new());
    cx.interaction
        .create_response(&cx.ctx.http, CreateInteractionResponse::Message(message))
        .await?;
    Ok(())
}

async fn notify(
    state: &CountingState,
    cx: &InvocationCtx<'_>,
    guild: i64,
    sub: SubCommandOptions<'_>,
) -> Result<()> {
    let (name, options) = subcommand(sub)?;
    let mut options = parse_options(options);
    let pool = &cx.app.db;
    let user = as_i64(cx.interaction.user.id.get());
    let content = match name {
        "add" => {
            let channel = optional_option::<&GenericInteractionChannel, _>(
                &mut options,
                "channel",
            )
            .map(|channel| as_i64(channel.id().get()))
            .ok_or(CountingError::MissingOption("channel"))?;
            let mode = optional_option::<&str, _>(&mut options, "mode")
                .and_then(NotifyMode::from_db)
                .ok_or(CountingError::MissingOption("mode"))?;
            let n: i64 = optional_option(&mut options, "n")
                .ok_or(CountingError::MissingOption("n"))?;
            let id = automation_store::add_notification(
                pool, guild, channel, user, mode, n,
            )
            .await?;
            state.automation.invalidate(channel).await;
            format!(
                "🔔 You'll get a DM from <#{channel}> {} (id `{id}`).",
                mode_text(mode, n)
            )
        },
        "list" => {
            let list =
                automation_store::list_notifications(pool, user, guild).await?;
            if list.is_empty() {
                "You have no counting notifications here.".to_owned()
            } else {
                let lines = list
                    .iter()
                    .map(|(channel, notification)| {
                        notification_line(*channel, notification)
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("🔔 Your counting notifications:\n{lines}")
                    .chars()
                    .take(NOTIFY_LIST_CHARS)
                    .collect()
            }
        },
        "remove" => {
            let id: i64 = optional_option(&mut options, "id")
                .ok_or(CountingError::MissingOption("id"))?;
            let channel = automation_store::remove_notification(pool, user, id)
                .await?
                .ok_or(CountingError::NotifyNotFound)?;
            state.automation.invalidate(channel).await;
            format!("Notification `{id}` removed.")
        },
        _ => return Err(CountingError::MissingOption("subcommand")),
    };
    reply_ephemeral(cx, content).await
}

fn leaderboard_option() -> CreateCommandOption<'static> {
    let mut board =
        CreateCommandOption::new(CommandOptionType::String, "board", "Which board");
    for kind in Board::ALL {
        board = board.add_string_choice(kind.label(), kind.as_str());
    }
    let scope =
        CreateCommandOption::new(CommandOptionType::String, "scope", "Which scope")
            .add_string_choice("This server", "server")
            .add_string_choice("This channel", "channel")
            .add_string_choice("Global (all servers)", "global");
    let period = CreateCommandOption::new(
        CommandOptionType::String,
        "period",
        "Which period",
    )
    .add_string_choice("All time", "all")
    .add_string_choice("This month", "month");
    CreateCommandOption::new(
        CommandOptionType::SubCommand,
        "leaderboard",
        "Show a counting leaderboard.",
    )
    .add_sub_option(board)
    .add_sub_option(scope)
    .add_sub_option(period)
}

pub(super) fn definition() -> CreateCommand<'static> {
    guild_command("counting", "Counting stats, leaderboards and saves.")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "stats",
                "Show counting stats.",
            )
            .add_sub_option(CreateCommandOption::new(
                CommandOptionType::User,
                "user",
                "Whose stats (default: you)",
            )),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "server",
            "Show this server's counting channels.",
        ))
        .add_option(leaderboard_option())
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "next",
                "Show the next number.",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Channel,
                    "channel",
                    "Counting channel",
                )
                .channel_types(vec![ChannelType::Text, ChannelType::News]),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommandGroup,
                "saves",
                "Counting saves.",
            )
            .add_sub_option(CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "show",
                "Show your saves and the server's.",
            ))
            .add_sub_option(CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "donate",
                "Give one of your saves to the server.",
            ))
            .add_sub_option(CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "buy",
                "Buy one save with coins (once a day).",
            )),
        )
        .add_option(notify_group())
}

fn saves_embed(user: i32, guild: saves::GuildSaves) -> CreateEmbed<'static> {
    CreateEmbed::new()
        .title("🔢 Counting saves")
        .colour(Colour::TEAL)
        .description(format!(
            "Buy one a day for {} coins with /counting saves buy.",
            engine::coins_text(SAVE_PRICE_COINS)
        ))
        .field(
            "Your saves",
            format!(
                "{} / {}",
                format_saves(user),
                PERSONAL_CAP_QUARTERS / QUARTERS_PER_SAVE
            ),
            true,
        )
        .field(
            "Server saves",
            format!("{} / {}", format_saves(guild.quarters), guild.cap),
            true,
        )
}

async fn resolve_channel(
    cx: &InvocationCtx<'_>,
    guild: i64,
    explicit: Option<i64>,
) -> Result<ChannelRow> {
    let pool = &cx.app.db;
    let wanted = explicit.unwrap_or_else(|| as_i64(cx.interaction.channel_id.get()));
    let row = store::channel(pool, wanted)
        .await?
        .filter(|row| row.enabled && row.guild_id == guild);
    if let Some(row) = row {
        return Ok(row);
    }
    if explicit.is_some() {
        return Err(CountingError::NotCountingChannel);
    }
    let mut rows = store::guild_channels(pool, guild).await?;
    match rows.len() {
        0 => Err(CountingError::NoCountingChannels),
        1 => rows.pop().ok_or(CountingError::NoCountingChannels),
        _ => Err(CountingError::NotCountingChannel),
    }
}

pub(super) async fn run(
    state: &CountingState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let (name, sub) = subcommand(cx.interaction.data.options())?;
    if name == "notify" {
        return notify(state, cx, guild, sub).await;
    }
    let pool = &cx.app.db;
    let invoker = cx.interaction.user.id;

    let (embed, components) = match name {
        "stats" => {
            let mut options = parse_options(sub);
            let target: Option<&serenity::all::User> =
                optional_option(&mut options, "user");
            let user = target.map_or(invoker, |user| user.id);
            let summary =
                stats::user_summary(pool, guild, as_i64(user.get())).await?;
            let personal = saves::user(pool, cx.me.slot, as_i64(user.get())).await?;
            let accuracy = summary
                .correct
                .saturating_mul(100)
                .checked_div(summary.correct.saturating_add(summary.wrong))
                .map_or_else(|| "-".to_owned(), |pct| format!("{pct}%"));
            let last = summary
                .last_count_secs
                .map_or_else(|| "-".to_owned(), |secs| format!("<t:{secs}:R>"));
            let embed = CreateEmbed::new()
                .title("🔢 Counting stats")
                .colour(Colour::TEAL)
                .description(format!("<@{user}>"))
                .field("Correct", summary.correct.to_string(), true)
                .field("Wrong", summary.wrong.to_string(), true)
                .field("Accuracy", accuracy, true)
                .field("Saves used", summary.saves_used.to_string(), true)
                .field("Best streak", summary.best_streak.to_string(), true)
                .field("Channels", summary.channels.to_string(), true)
                .field("Last count", last, true)
                .field(
                    "Personal saves",
                    format!(
                        "{} / {}",
                        format_saves(personal),
                        PERSONAL_CAP_QUARTERS / QUARTERS_PER_SAVE
                    ),
                    true,
                );
            (embed, Vec::new())
        },
        "server" => {
            let rows = store::guild_channels(pool, guild).await?;
            if rows.is_empty() {
                return Err(CountingError::NoCountingChannels);
            }
            let lines = rows
                .iter()
                .map(|row| {
                    let next = engine::expected(&row.state, row.rules)
                        .map_or_else(|| "-".to_owned(), |n| row.system.format(n));
                    format!(
                        "<#{}> — next **{next}**, best **{}**, fails **{}**",
                        row.channel_id, row.state.best, row.state.fails
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            let guild_saves = saves::guild(pool, cx.me.slot, guild).await?;
            let embed = CreateEmbed::new()
                .title("🔢 Counting channels")
                .colour(Colour::TEAL)
                .description(lines)
                .field(
                    "Server saves",
                    format!(
                        "{} / {}",
                        format_saves(guild_saves.quarters),
                        guild_saves.cap
                    ),
                    false,
                );
            (embed, Vec::new())
        },
        "leaderboard" => {
            let mut options = parse_options(sub);
            let board = optional_option::<&str, _>(&mut options, "board")
                .map_or(Some(Board::Users), Board::parse)
                .ok_or(CountingError::MissingOption("board"))?;
            let period = optional_option::<&str, _>(&mut options, "period")
                .map_or(Some(Period::All), Period::parse)
                .ok_or(CountingError::MissingOption("period"))?;
            let scope_name = optional_option::<&str, _>(&mut options, "scope");
            if scope_name == Some("global") {
                let (embed, components) = global::view(
                    state,
                    &cx.ctx.http,
                    pool,
                    cx.me.slot,
                    board,
                    period,
                    1,
                )
                .await?;
                return reply(&cx.ctx.http, cx.interaction, embed, components).await;
            }
            let channel_scope = scope_name == Some("channel");
            let channel_id = if channel_scope {
                let here = as_i64(cx.interaction.channel_id.get());
                settings::load(pool, here)
                    .await?
                    .filter(|config| config.guild_id == guild)
                    .ok_or(CountingError::NotCountingChannel)?;
                Some(here)
            } else {
                None
            };
            let scope = Scope { guild_id: guild, channel_id };
            let data = leaderboard::page(pool, board, scope, period, 1).await?;
            leaderboard::render(board, scope, period, 1, &data)
        },
        "next" => {
            let mut options = parse_options(sub);
            let explicit = optional_option::<&GenericInteractionChannel, _>(
                &mut options,
                "channel",
            )
            .map(|channel| as_i64(channel.id().get()));
            let row = resolve_channel(cx, guild, explicit).await?;
            let next = engine::expected(&row.state, row.rules)
                .map_or_else(|| "-".to_owned(), |n| row.system.format(n));
            let last = row
                .state
                .recent
                .first()
                .map_or_else(|| "-".to_owned(), |id| format!("<@{id}>"));
            let listed = state
                .config
                .get(pool, row.channel_id)
                .await?
                .is_none_or(|config| config.global_listed);
            let global =
                GlobalStatus::of(row.run_solo, row.run_no_fail, listed).label();
            let embed = CreateEmbed::new()
                .title("🔢 Counting")
                .colour(Colour::TEAL)
                .field("Channel", format!("<#{}>", row.channel_id), true)
                .field("Next number", next, true)
                .field(
                    "Mode",
                    format!(
                        "{} · {}",
                        row.system.label(),
                        row.rules.sequence.describe()
                    ),
                    true,
                )
                .field("Best", row.state.best.to_string(), true)
                .field("Fails", row.state.fails.to_string(), true)
                .field("Last counter", last, true)
                .field("Global", global, false);
            (embed, Vec::new())
        },
        "saves" => {
            let (inner, _) = subcommand(sub)?;
            let user_id = as_i64(invoker.get());
            match inner {
                "show" => {
                    let guild_id =
                        cx.interaction.guild_id.ok_or(CountingError::GuildOnly)?;
                    if feature_tier(
                        &cx.ctx.http,
                        &cx.app.entitlements,
                        Feature::Counting,
                        cx.interaction.user.id,
                        Some(guild_id),
                    )
                    .await
                        >= Tier::Pro
                    {
                        saves::refill_if_due(pool, cx.me.slot, guild).await?;
                    }
                    let personal = saves::user(pool, cx.me.slot, user_id).await?;
                    let guild_saves = saves::guild(pool, cx.me.slot, guild).await?;
                    (saves_embed(personal, guild_saves), Vec::new())
                },
                "donate" => {
                    let donated =
                        saves::donate(pool, cx.me.slot, guild, user_id).await?;
                    let embed = CreateEmbed::new()
                        .title("🔢 Counting saves")
                        .colour(Colour::TEAL)
                        .description(format!(
                            "You gave the server 1 save. You have {}; the server has {} / {}.",
                            format_saves(donated.user_quarters),
                            format_saves(donated.guild.quarters),
                            donated.guild.cap
                        ));
                    (embed, Vec::new())
                },
                "buy" => {
                    let guild_id =
                        cx.interaction.guild_id.ok_or(CountingError::GuildOnly)?;
                    let Some(wallet) = cx
                        .caps
                        .get::<dyn Wallet>(CapScope::new(Some(guild_id), cx.me.slot))
                        .await
                    else {
                        return Err(CountingError::EconomyOff);
                    };
                    let bought =
                        saves::buy(pool, cx.me.slot, user_id, wallet.as_ref())
                            .await?;
                    let embed = CreateEmbed::new()
                        .title("🔢 Counting saves")
                        .colour(Colour::TEAL)
                        .description(format!(
                            "You bought 1 save for {} coins. You have {} / {}.",
                            engine::coins_text(bought.price),
                            format_saves(bought.user_quarters),
                            PERSONAL_CAP_QUARTERS / QUARTERS_PER_SAVE
                        ));
                    (embed, Vec::new())
                },
                _ => return Err(CountingError::MissingOption("subcommand")),
            }
        },
        _ => return Err(CountingError::MissingOption("subcommand")),
    };
    reply(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn leaderboard_component(
    cx: &ComponentCtx<'_>,
    board: Board,
    period: Period,
    channel_id: u64,
    page: u32,
) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let scope = Scope {
        guild_id: guild,
        channel_id: (channel_id != 0).then(|| as_i64(channel_id)),
    };
    let data = leaderboard::page(&cx.app.db, board, scope, period, page).await?;
    let (embed, components) = leaderboard::render(board, scope, period, page, &data);
    update(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn global_leaderboard_component(
    state: &CountingState,
    cx: &ComponentCtx<'_>,
    board: Board,
    period: Period,
    page: u32,
) -> Result<()> {
    let (embed, components) = global::view(
        state,
        &cx.ctx.http,
        &cx.app.db,
        cx.me.slot,
        board,
        period,
        page,
    )
    .await?;
    update(&cx.ctx.http, cx.interaction, embed, components).await
}
