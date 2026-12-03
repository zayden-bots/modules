use serenity::all::{
    ButtonStyle,
    CreateCommand,
    CreateComponent,
    CreateEmbedAuthor,
};
use zayden_core::{
    ComponentCtx,
    InvocationCtx,
    button,
    button_row,
    display_name,
    guild_command,
    reply,
    update,
};

use super::{base_embed, guild_id};
use crate::custom_id::{PartyId, TodPick};
use crate::draw;
use crate::error::{PartyError, Result};
use crate::kind::PromptKind;
use crate::state::PartyState;

pub(super) fn definition() -> CreateCommand<'static> {
    guild_command("tod", "Play Truth or Dare.")
}

const fn kind_of(pick: TodPick) -> PromptKind {
    match pick {
        TodPick::Truth => PromptKind::Truth,
        TodPick::Dare => PromptKind::Dare,
    }
}

fn pick_buttons(state: &PartyState) -> Vec<serenity::all::CreateButton<'static>> {
    vec![
        button(
            PartyId::Tod(TodPick::Truth),
            state.voice.truth,
            ButtonStyle::Success,
        ),
        button(PartyId::Tod(TodPick::Dare), state.voice.dare, ButtonStyle::Danger),
        button(PartyId::TodRandom, "Random", ButtonStyle::Secondary),
    ]
}

pub(super) async fn run(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let settings =
        state.settings.get(&cx.app.db, guild, cx.me.application_i64()).await?;
    if !settings.is_enabled(PromptKind::Truth)
        && !settings.is_enabled(PromptKind::Dare)
    {
        return Err(PartyError::KindDisabled(PromptKind::Truth));
    }

    let embed =
        base_embed(state, state.voice.tod_title).description(state.voice.tod_intro);
    reply(&cx.ctx.http, cx.interaction, embed, vec![button_row(pick_buttons(state))])
        .await
}

pub(super) async fn pick(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    pick: TodPick,
) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let prompt =
        draw::draw(state, &cx.app.db, guild, cx.me.application_i64(), kind_of(pick))
            .await?;

    let heading = match pick {
        TodPick::Truth => state.voice.truth,
        TodPick::Dare => state.voice.dare,
    };
    let nick = cx.interaction.member.as_ref().and_then(|m| m.nick.as_deref());
    let name = display_name(&cx.interaction.user, nick);

    let mut buttons = pick_buttons(state);
    buttons.push(button(PartyId::TodSkip(pick), "Skip", ButtonStyle::Secondary));
    let embed = base_embed(state, state.voice.tod_title)
        .author(CreateEmbedAuthor::new(format!("{name} picked {heading}")))
        .description(prompt.body);
    let components: Vec<CreateComponent<'static>> = vec![button_row(buttons)];
    update(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn random(state: &PartyState, cx: &ComponentCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let settings =
        state.settings.get(&cx.app.db, guild, cx.me.application_i64()).await?;
    let truth = settings.is_enabled(PromptKind::Truth);
    let dare = settings.is_enabled(PromptKind::Dare);
    let chosen = match (truth, dare) {
        (true, true) => {
            if rand::random_bool(0.5) {
                TodPick::Truth
            } else {
                TodPick::Dare
            }
        },
        (true, false) => TodPick::Truth,
        (false, true) => TodPick::Dare,
        (false, false) => {
            return Err(PartyError::KindDisabled(PromptKind::Truth));
        },
    };
    pick(state, cx, chosen).await
}
