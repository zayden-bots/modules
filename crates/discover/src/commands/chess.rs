use jiff::Timestamp;
use serenity::all::{
    CommandOptionType,
    CreateAttachment,
    CreateCommand,
    CreateCommandOption,
    EditInteractionResponse,
};
use zayden_core::{ComponentCtx, InvocationCtx, guild_command};

use crate::attempts::Solver;
use crate::chess::{self, PNG_NAME};
use crate::error::{DiscoverError, Result};
use crate::state::DiscoverState;

pub(super) fn definition() -> CreateCommand<'static> {
    guild_command("chess", "Chess puzzles.").add_option(CreateCommandOption::new(
        CommandOptionType::SubCommand,
        "daily",
        "Today's Lichess puzzle.",
    ))
}

pub(super) async fn run(
    state: &DiscoverState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    cx.interaction.defer(&cx.ctx.http).await?;

    let puzzle = state.daily_puzzle(&cx.app.http, Timestamp::now()).await?;
    let png = state.chess_png(&puzzle).await?;

    cx.interaction
        .edit_response(
            &cx.ctx.http,
            EditInteractionResponse::new()
                .embed(chess::embed(&puzzle))
                .new_attachment(CreateAttachment::bytes(png.to_vec(), PNG_NAME))
                .components(chess::components(&puzzle)),
        )
        .await?;
    Ok(())
}

pub(super) async fn show_solution(
    state: &DiscoverState,
    cx: &ComponentCtx<'_>,
    id: &str,
) -> Result<()> {
    let content = match state.puzzle_by_id(&cx.app.http, id, Timestamp::now()).await
    {
        Ok(Some(puzzle)) => {
            let solver = Solver {
                guild: cx.interaction.guild_id.ok_or(DiscoverError::GuildOnly)?,
                slot: cx.me.slot,
                user: cx.interaction.user().id,
                puzzle: &puzzle.id,
            };
            let spoiled = solver.mark_seen(&cx.app.db).await?;
            let mut content = chess::solution_text(&puzzle);
            if spoiled {
                content.push('\n');
                content.push_str(chess::SPOILED);
            }
            content
        },
        Ok(None) => rotated(id),
        Err(error) => {
            tracing::warn!(?error, puzzle_id = id, "chess solution lookup failed");
            rotated(id)
        },
    };
    cx.ephemeral(content).await?;
    Ok(())
}

fn rotated(id: &str) -> String {
    format!(
        "That puzzle has rotated out. See it on Lichess: {}",
        chess::puzzle_url(id)
    )
}
