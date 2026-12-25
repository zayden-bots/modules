use serenity::all::{
    ButtonStyle,
    CreateCommandOption,
    CreateComponent,
    CreateEmbed,
};
use zayden_app::applications::Slot;
use zayden_core::{
    ComponentCtx,
    InvocationCtx,
    button,
    button_row,
    mentions,
    reply,
    reply_component,
    update,
};

use super::{base_embed, guild_id, subcommand};
use crate::custom_id::PartyId;
use crate::draw;
use crate::error::{Result, RoundError};
use crate::kind::PromptKind;
use crate::round::tally::{Tally, TallyGame, TallyRound};
use crate::state::PartyState;

pub(super) fn definition() -> CreateCommandOption<'static> {
    subcommand("nhie", "Never have I ever...")
}

fn render(
    state: &PartyState,
    round: u64,
    r: &TallyRound,
) -> (CreateEmbed<'static>, Vec<CreateComponent<'static>>) {
    let voice = state.voice;
    let counts = r.tally.counts();
    let have = r.tally.voters(0);
    let never = r.tally.voters(1);
    let body = r.body.trim_end_matches(['.', '!', '?']);

    let embed = base_embed(state, voice.nhie_title)
        .description(format!("Never have I ever {body}."))
        .field(
            format!(
                "{} — {}",
                voice.nhie_have,
                counts.first().copied().unwrap_or(0)
            ),
            mentions(&have, 30),
            true,
        )
        .field(
            format!(
                "{} — {}",
                voice.nhie_never,
                counts.get(1).copied().unwrap_or(0)
            ),
            mentions(&never, 30),
            true,
        );
    let buttons = vec![
        button(
            PartyId::Nhie { round, have: true },
            voice.nhie_have,
            ButtonStyle::Success,
        ),
        button(
            PartyId::Nhie { round, have: false },
            voice.nhie_never,
            ButtonStyle::Danger,
        ),
        button(PartyId::NhieNext, "Next", ButtonStyle::Secondary),
    ];
    (embed, vec![button_row(buttons)])
}

async fn new_round(
    state: &PartyState,
    pool: &sqlx::PgPool,
    guild: i64,
    slot: Slot,
) -> Result<(u64, TallyRound)> {
    let prompt = draw::draw(state, pool, guild, slot, PromptKind::Nhie).await?;
    let round = TallyRound {
        game: TallyGame::Nhie,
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
    let (embed, components) = render(state, id, &round);
    reply(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn vote(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round: u64,
    have: bool,
) -> Result<()> {
    let user = cx.interaction.user().id.get();
    let snapshot = state
        .tallies
        .with(round, |r| r.tally.vote(user, usize::from(!have)).map(|_| r.clone()))
        .ok_or(RoundError::Ended)??;
    let (embed, components) = render(state, round, &snapshot);
    update(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn next(state: &PartyState, cx: &ComponentCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let (id, round) = new_round(state, &cx.app.db, guild, cx.me.slot).await?;
    let (embed, components) = render(state, id, &round);
    reply_component(&cx.ctx.http, cx.interaction, embed, components).await
}
