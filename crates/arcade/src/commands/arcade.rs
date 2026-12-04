use serenity::all::{
    Colour,
    CommandOptionType,
    CreateCommand,
    CreateCommandOption,
    CreateEmbed,
    ResolvedValue,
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

use super::guild_id;
use crate::custom_id::LbNav;
use crate::error::{ArcadeError, Result};
use crate::game::Game;
use crate::{counting, leaderboard, scores};

pub(super) fn definition() -> CreateCommand<'static> {
    let mut game =
        CreateCommandOption::new(CommandOptionType::String, "game", "Which game")
            .required(true);
    for game_kind in Game::ALL {
        game = game.add_string_choice(game_kind.label(), game_kind.as_str());
    }
    guild_command("arcade", "Arcade leaderboards and stats.")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "leaderboard",
                "Show an arcade leaderboard.",
            )
            .add_sub_option(game)
            .add_sub_option(CreateCommandOption::new(
                CommandOptionType::Boolean,
                "global",
                "Show scores from every server",
            )),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "counting",
            "Show this server's counting stats.",
        ))
}

pub(super) async fn run(cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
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
    let pool = &cx.app.db;

    let (embed, components) = match name {
        "leaderboard" => {
            let mut options = parse_options(sub);
            let game: &str = optional_option(&mut options, "game")
                .ok_or(ArcadeError::MissingOption("game"))?;
            let game =
                Game::parse(game).ok_or(ArcadeError::MissingOption("game"))?;
            let global: bool =
                optional_option(&mut options, "global").unwrap_or(false);
            let scope = if global { None } else { Some(guild) };
            let page = scores::page(pool, game, scope, 1).await?;
            leaderboard::render(game, global, 1, &page)
        },
        "counting" => {
            let row = counting::get(pool, guild)
                .await?
                .ok_or(ArcadeError::CountingNotSetUp)?;
            let channel = row.channel_id.ok_or(ArcadeError::CountingNotSetUp)?;
            let last = row
                .state
                .last_user_id
                .map_or_else(|| "-".to_owned(), |id| format!("<@{id}>"));
            let embed = CreateEmbed::new()
                .title("🔢 Counting")
                .colour(Colour::TEAL)
                .field("Channel", format!("<#{channel}>"), true)
                .field("Next number", (row.state.current + 1).to_string(), true)
                .field("Best", row.state.best.to_string(), true)
                .field("Fails", row.state.fails.to_string(), true)
                .field("Last counter", last, true);
            (embed, Vec::new())
        },
        _ => return Err(ArcadeError::MissingOption("subcommand")),
    };
    reply(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn leaderboard_component(
    cx: &ComponentCtx<'_>,
    game: Game,
    global: bool,
    page: u32,
    nav: LbNav,
) -> Result<()> {
    let pool = &cx.app.db;
    let scope = if global { None } else { Some(guild_id(cx.interaction.guild_id)?) };
    let target = match nav {
        LbNav::Prev | LbNav::Next => page,
        LbNav::Me => {
            let rank = scores::rank(
                pool,
                game,
                scope,
                as_i64(cx.interaction.user.id.get()),
            )
            .await?
            .ok_or(ArcadeError::NotRanked)?;
            scores::page_of_rank(rank)
        },
    };
    let data = scores::page(pool, game, scope, target).await?;
    let (embed, components) = leaderboard::render(game, global, target, &data);
    update(&cx.ctx.http, cx.interaction, embed, components).await
}
