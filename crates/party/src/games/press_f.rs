use serenity::all::{
    ButtonStyle,
    CommandOptionType,
    CreateCommand,
    CreateCommandOption,
    CreateComponent,
    CreateEmbed,
};
use zayden_core::{
    ComponentCtx,
    InvocationCtx,
    button,
    button_row,
    escape_markdown,
    guild_command,
    optional_option,
    parse_options,
    reply,
    update,
};

use super::base_embed;
use crate::custom_id::PartyId;
use crate::error::{Result, RoundError};
use crate::round::press_f::PressF;
use crate::state::PartyState;

pub(super) fn definition() -> CreateCommand<'static> {
    guild_command("pressf", "Press F to pay respects.").add_option(
        CreateCommandOption::new(
            CommandOptionType::String,
            "thing",
            "What to pay respects to",
        )
        .required(false)
        .max_length(100),
    )
}

fn render(
    state: &PartyState,
    round: u64,
    r: &PressF,
) -> (CreateEmbed<'static>, Vec<CreateComponent<'static>>) {
    let description = r.thing.as_ref().map_or_else(
        || "Paying respects.".to_owned(),
        |thing| format!("Paying respects to **{}**.", escape_markdown(thing)),
    );
    let embed = base_embed(state, state.voice.press_f_title)
        .description(description)
        .field("Respects paid", r.count().to_string(), false);
    let buttons =
        vec![button(PartyId::PressF { round }, "F", ButtonStyle::Secondary)];
    (embed, vec![button_row(buttons)])
}

pub(super) async fn run(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    let mut options = parse_options(cx.interaction.data.options());
    let thing: Option<&str> = optional_option(&mut options, "thing");
    let thing = thing.map(str::to_owned);
    let round = PressF::new(thing);
    let id = state.press_f.insert(round.clone());
    let (embed, components) = render(state, id, &round);
    reply(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn pay(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round: u64,
) -> Result<()> {
    let user = cx.interaction.user.id.get();
    let snapshot = state
        .press_f
        .with(round, |r| r.pay(user).map(|_| r.clone()))
        .ok_or(RoundError::Ended)??;
    let (embed, components) = render(state, round, &snapshot);
    update(&cx.ctx.http, cx.interaction, embed, components).await
}
