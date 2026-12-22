use zayden_core::{ComponentCtx, as_i64, update};

use super::guild_id;
use crate::custom_id::LbNav;
use crate::error::{ArcadeError, Result};
use crate::game::Game;
use crate::{leaderboard, scores};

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
                cx.me.slot,
                game,
                scope,
                as_i64(cx.interaction.user.id.get()),
            )
            .await?
            .ok_or(ArcadeError::NotRanked)?;
            scores::page_of_rank(rank)
        },
    };
    let data = scores::page(pool, cx.me.slot, game, scope, target).await?;
    let (embed, components) = leaderboard::render(game, global, target, &data);
    update(&cx.ctx.http, cx.interaction, embed, components).await
}
