use serenity::all::{
    ChannelType,
    Colour,
    CommandOptionType,
    CreateCommand,
    CreateCommandOption,
    CreateEmbed,
};
use zayden_core::{
    ComponentCtx,
    InvocationCtx,
    as_i64,
    guild_command,
    optional_option,
    parse_options,
    reply,
    update,
};

use super::{guild_id, subcommand};
use crate::engine::{self, PERSONAL_CAP_QUARTERS, QUARTERS_PER_SAVE, format_saves};
use crate::error::{CountingError, Result};
use crate::leaderboard::{self, Board, Period, Scope};
use crate::store::{self, ChannelRow};
use crate::{saves, settings, stats};

fn leaderboard_option() -> CreateCommandOption<'static> {
    let mut board =
        CreateCommandOption::new(CommandOptionType::String, "board", "Which board");
    for kind in Board::ALL {
        board = board.add_string_choice(kind.label(), kind.as_str());
    }
    let scope =
        CreateCommandOption::new(CommandOptionType::String, "scope", "Which scope")
            .add_string_choice("This server", "server")
            .add_string_choice("This channel", "channel");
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
            )),
        )
}

fn saves_embed(user: i32, guild: saves::GuildSaves) -> CreateEmbed<'static> {
    CreateEmbed::new()
        .title("🔢 Counting saves")
        .colour(Colour::TEAL)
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

pub(super) async fn run(cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let (name, sub) = subcommand(cx.interaction.data.options())?;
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
            let personal = saves::user(pool, as_i64(user.get())).await?;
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
            let guild_saves = saves::guild(pool, guild).await?;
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
            let channel_scope =
                optional_option::<&str, _>(&mut options, "scope") == Some("channel");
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
            let explicit = optional_option::<
                &serenity::all::GenericInteractionChannel,
                _,
            >(&mut options, "channel")
            .map(|channel| as_i64(channel.id().get()));
            let row = resolve_channel(cx, guild, explicit).await?;
            let next = engine::expected(&row.state, row.rules)
                .map_or_else(|| "-".to_owned(), |n| row.system.format(n));
            let last = row
                .state
                .recent
                .first()
                .map_or_else(|| "-".to_owned(), |id| format!("<@{id}>"));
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
                .field("Last counter", last, true);
            (embed, Vec::new())
        },
        "saves" => {
            let (inner, _) = subcommand(sub)?;
            let user_id = as_i64(invoker.get());
            match inner {
                "show" => {
                    let personal = saves::user(pool, user_id).await?;
                    let guild_saves = saves::guild(pool, guild).await?;
                    (saves_embed(personal, guild_saves), Vec::new())
                },
                "donate" => {
                    let donated = saves::donate(pool, guild, user_id).await?;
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
