use jiff::Timestamp;
use zayden_core::{ComponentCtx, InvocationCtx, reply, update};

use super::render::render_board;
use crate::error::{PartyError, Result};
use crate::games::guild_id;
use crate::state::PartyState;
use crate::trivia::{Period, leaderboard};

pub(super) async fn run(
    state: &PartyState,
    cx: &InvocationCtx<'_>,
    period: Period,
) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let since = period.current_start(Timestamp::now());
    let page = leaderboard::page(
        &cx.app.db,
        guild,
        cx.me.application_i64(),
        since,
        None,
        0,
    )
    .await?;
    let (embed, components) = render_board(state, period, 0, &page);
    reply::<PartyError>(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(crate) async fn page(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    period: Period,
    page_no: u32,
) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let since = period.current_start(Timestamp::now());
    let page = leaderboard::page(
        &cx.app.db,
        guild,
        cx.me.application_i64(),
        since,
        None,
        page_no,
    )
    .await?;
    let (embed, components) = render_board(state, period, page_no, &page);
    update(&cx.ctx.http, cx.interaction, embed, components).await
}
