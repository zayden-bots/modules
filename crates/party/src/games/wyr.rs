use serenity::all::{
    ButtonStyle,
    CreateCommandOption,
    CreateComponent,
    CreateEmbed,
};
use zayden_app::applications::Slot;
use zayden_core::text::truncate;
use zayden_core::{
    ComponentCtx,
    InvocationCtx,
    button,
    button_row,
    reply,
    reply_component,
    update,
};

use super::{base_embed, guild_id, subcommand};
use crate::custom_id::PartyId;
use crate::draw;
use crate::error::{PartyError, Result, RoundError};
use crate::kind::PromptKind;
use crate::prompt::wyr_options;
use crate::round::tally::{Tally, TallyGame, TallyRound};
use crate::state::PartyState;

pub(super) fn definition() -> CreateCommandOption<'static> {
    subcommand("wyr", "Would you rather...")
}

fn percent(count: usize, total: usize) -> usize {
    count.saturating_mul(100).checked_div(total).unwrap_or(0)
}

fn render(
    state: &PartyState,
    round: u64,
    r: &TallyRound,
) -> Result<(CreateEmbed<'static>, Vec<CreateComponent<'static>>)> {
    let (a, b) = wyr_options(&r.body).ok_or(PartyError::InvalidBody)?;
    let counts = r.tally.counts();
    let total = r.tally.total();
    let count_a = counts.first().copied().unwrap_or(0);
    let count_b = counts.get(1).copied().unwrap_or(0);

    let embed = base_embed(state, state.voice.wyr_title)
        .description(format!("Would you rather **{a}** or **{b}**?"))
        .field(
            format!("A — {count_a} ({}%)", percent(count_a, total)),
            a.to_owned(),
            true,
        )
        .field(
            format!("B — {count_b} ({}%)", percent(count_b, total)),
            b.to_owned(),
            true,
        );
    let buttons = vec![
        button(
            PartyId::Wyr { round, option: 0 },
            format!("A: {}", truncate(a, 77, "…")),
            ButtonStyle::Primary,
        ),
        button(
            PartyId::Wyr { round, option: 1 },
            format!("B: {}", truncate(b, 77, "…")),
            ButtonStyle::Primary,
        ),
        button(PartyId::WyrNext, "Next", ButtonStyle::Secondary),
    ];
    Ok((embed, vec![button_row(buttons)]))
}

async fn new_round(
    state: &PartyState,
    pool: &sqlx::PgPool,
    guild: i64,
    slot: Slot,
) -> Result<(u64, TallyRound)> {
    let prompt = draw::draw(state, pool, guild, slot, PromptKind::Wyr).await?;
    wyr_options(&prompt.body).ok_or(PartyError::InvalidBody)?;
    let round = TallyRound {
        game: TallyGame::Wyr,
        prompt_id: prompt.id,
        body: prompt.body,
        tally: Tally::new(2),
    };
    let id = state.tallies.insert(round.clone());
    Ok((id, round))
}

pub(super) async fn run(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let (id, round) = new_round(state, &cx.app.db, guild, cx.me.slot).await?;
    let (embed, components) = render(state, id, &round)?;
    reply(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn vote(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round: u64,
    option: usize,
) -> Result<()> {
    let user = cx.interaction.user().id.get();
    let snapshot = state
        .tallies
        .with(round, |r| r.tally.vote(user, option).map(|_| r.clone()))
        .ok_or(RoundError::Ended)??;
    let (embed, components) = render(state, round, &snapshot)?;
    update(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn next(state: &PartyState, cx: &ComponentCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let (id, round) = new_round(state, &cx.app.db, guild, cx.me.slot).await?;
    let (embed, components) = render(state, id, &round)?;
    reply_component(&cx.ctx.http, cx.interaction, embed, components).await
}
