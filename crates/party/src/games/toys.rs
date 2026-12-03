use rand::random_range;
use serenity::all::{CommandOptionType, CreateCommand, CreateCommandOption};
use zayden_core::{
    InvocationCtx,
    escape_markdown,
    guild_command,
    optional_option,
    parse_options,
    reply,
};

use super::base_embed;
use crate::error::{PartyError, Result};
use crate::fun::{parse_choices, rate_score, reverse as reverse_text, utc_today};
use crate::state::PartyState;

fn text_option(
    name: &'static str,
    description: &'static str,
    max_length: u16,
) -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::String, name, description)
        .required(true)
        .max_length(max_length)
}

pub(super) fn rate_definition() -> CreateCommand<'static> {
    guild_command("rate", "Rate anything out of 10.").add_option(text_option(
        "thing",
        "What to rate",
        100,
    ))
}

pub(super) fn choose_definition() -> CreateCommand<'static> {
    guild_command("choose", "Choose between options.").add_option(text_option(
        "options",
        "Options separated by commas or |",
        500,
    ))
}

pub(super) fn reverse_definition() -> CreateCommand<'static> {
    guild_command("reverse", "Reverse some text.").add_option(text_option(
        "text",
        "Text to reverse",
        500,
    ))
}

#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "{thing} and {score} are literal template tokens"
)]
pub(super) async fn rate(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    let mut options = parse_options(cx.interaction.data.options());
    let thing: &str = optional_option(&mut options, "thing")
        .ok_or(PartyError::MissingOption("thing"))?;
    let score = rate_score(thing, utc_today());
    let line = state
        .voice
        .rate_line
        .replace("{thing}", &format!("**{}**", escape_markdown(thing)))
        .replace("{score}", &score.to_string());
    let embed = base_embed(state, "Rating").description(line);
    reply(&cx.ctx.http, cx.interaction, embed, Vec::new()).await
}

#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "{choice} is a literal template token"
)]
pub(super) async fn choose(
    state: &PartyState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    let mut options = parse_options(cx.interaction.data.options());
    let raw: &str = optional_option(&mut options, "options")
        .ok_or(PartyError::MissingOption("options"))?;
    let choices = parse_choices(raw)?;
    let choice = choices
        .get(random_range(0..choices.len()))
        .copied()
        .ok_or(PartyError::InvalidChoices)?;
    let embed = base_embed(state, "Decision")
        .description(
            state
                .voice
                .choose_line
                .replace("{choice}", &format!("**{}**", escape_markdown(choice))),
        )
        .field(
            "Options",
            choices
                .iter()
                .map(|c| escape_markdown(c))
                .collect::<Vec<_>>()
                .join(", "),
            false,
        );
    reply(&cx.ctx.http, cx.interaction, embed, Vec::new()).await
}

pub(super) async fn reverse(
    state: &PartyState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    let mut options = parse_options(cx.interaction.data.options());
    let text: &str = optional_option(&mut options, "text")
        .ok_or(PartyError::MissingOption("text"))?;
    let embed = base_embed(state, state.voice.reverse_title)
        .description(escape_markdown(&reverse_text(text)));
    reply(&cx.ctx.http, cx.interaction, embed, Vec::new()).await
}
