use serenity::all::{
    CommandOptionType,
    CreateCommandOption,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    ResolvedValue,
    UserId,
};
use zayden_core::{
    InvocationCtx,
    as_i64,
    display_name,
    escape_markdown,
    parse_options,
    reply,
};

use super::{base_embed, subcommand};
use crate::draw;
use crate::error::{PartyError, Result};
use crate::fun::{fill_pair, ship_name, ship_score, utc_today};
use crate::kind::PromptKind;
use crate::pairing::{Pairing, pairing};
use crate::state::PartyState;

pub(super) fn definition() -> CreateCommandOption<'static> {
    subcommand("ship", "How compatible are two people?")
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::User,
                "first",
                "First person",
            )
            .required(true),
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::User,
                "second",
                "Second person (defaults to you)",
            )
            .required(false),
        )
}

pub(super) async fn run(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = cx.interaction.guild_id.ok_or(PartyError::GuildOnly)?;
    let options = parse_options(cx.options());

    let Some(ResolvedValue::User(first, first_member)) = options.get("first") else {
        return Err(PartyError::MissingOption("first"));
    };
    let first_name =
        display_name(first, first_member.and_then(|m| m.nick.as_deref()));

    let (second_id, second_name) = if let Some(ResolvedValue::User(second, member)) =
        options.get("second")
    {
        (
            second.id.get(),
            display_name(second, member.and_then(|m| m.nick.as_deref())),
        )
    } else {
        let nick = cx.interaction.member.as_ref().and_then(|m| m.nick.as_deref());
        (cx.interaction.user.id.get(), display_name(&cx.interaction.user, nick))
    };

    let first_id = first.id.get();
    let pool = &cx.app.db;
    let pairing =
        pairing(&cx.caps, pool, guild, first.id, UserId::new(second_id)).await;
    if let Some(refusal) = pairing.refusal() {
        cx.interaction
            .create_response(
                &cx.ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .ephemeral(true)
                        .content(refusal),
                ),
            )
            .await?;
        return Ok(());
    }

    let score = ship_score(first_id, second_id, utc_today());
    let prompt = draw::draw(
        state,
        pool,
        as_i64(guild.get()),
        cx.me.slot,
        PromptKind::ShipLine,
    )
    .await?;

    let filled = usize::from(score / 10);
    let bar = format!(
        "{}{}",
        "💗".repeat(filled),
        "🖤".repeat(10_usize.saturating_sub(filled))
    );
    let line = fill_pair(
        &prompt.body,
        &format!("<@{first_id}>"),
        &format!("<@{second_id}>"),
    );
    let couple = if pairing == Pairing::Partners {
        "\n\nNot that they need it: they're already a power couple. 👑"
    } else {
        ""
    };
    let embed = base_embed(state, state.voice.ship_title).description(format!(
        "**{}**\n{score}% {bar}\n\n{line}{couple}",
        escape_markdown(&ship_name(first_name, second_name))
    ));
    reply(&cx.ctx.http, cx.interaction, embed, Vec::new()).await
}
