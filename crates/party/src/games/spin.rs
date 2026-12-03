use rand::random_range;
use serenity::all::{
    ButtonStyle,
    CommandOptionType,
    CreateCommand,
    CreateCommandOption,
    CreateComponent,
    CreateEmbed,
    GenericChannelId,
    GetMessages,
    ResolvedValue,
};
use serenity::http::Http;
use zayden_core::{
    ComponentCtx,
    InvocationCtx,
    button,
    button_row,
    guild_command,
    parse_options,
    reply,
    reply_component,
};

use super::{base_embed, guild_id};
use crate::custom_id::PartyId;
use crate::draw;
use crate::error::{PartyError, Result, RoundError};
use crate::fun::{fill_pair, spin_candidates};
use crate::kind::PromptKind;
use crate::rating::Rating;
use crate::state::PartyState;

pub(super) fn definition(rating: Rating) -> CreateCommand<'static> {
    guild_command("spin", "Spin the bottle.").add_option(
        CreateCommandOption::new(
            CommandOptionType::User,
            "player",
            "Who the bottle lands on",
        )
        .required(rating == Rating::Adult),
    )
}

async fn recent_target(
    http: &Http,
    channel: GenericChannelId,
    invoker: u64,
) -> Result<u64> {
    let messages = match channel.messages(http, GetMessages::new().limit(50)).await {
        Ok(messages) => messages,
        Err(serenity::Error::Http(error))
            if error.status_code().is_some_and(|status| status.as_u16() == 403) =>
        {
            return Err(PartyError::NoChannelAccess);
        },
        Err(error) => return Err(error.into()),
    };
    let candidates = spin_candidates(
        messages.iter().map(|m| (m.author.id.get(), m.author.bot())),
        invoker,
    );
    if candidates.is_empty() {
        return Err(PartyError::NoSpinTarget);
    }
    candidates
        .get(random_range(0..candidates.len()))
        .copied()
        .ok_or(PartyError::NoSpinTarget)
}

async fn build(
    state: &PartyState,
    pool: &sqlx::PgPool,
    guild: i64,
    app: i64,
    spinner: u64,
    target: u64,
) -> Result<(CreateEmbed<'static>, Vec<CreateComponent<'static>>)> {
    let prompt = draw::draw(state, pool, guild, app, PromptKind::Spin).await?;
    let description =
        fill_pair(&prompt.body, &format!("<@{spinner}>"), &format!("<@{target}>"));
    let embed = base_embed(state, state.voice.spin_title).description(description);
    if state.rating == Rating::Adult {
        return Ok((embed, Vec::new()));
    }
    let buttons =
        vec![button(PartyId::SpinAgain, "Spin again", ButtonStyle::Secondary)];
    Ok((embed, vec![button_row(buttons)]))
}

pub(super) async fn run(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let spinner = cx.interaction.user.id.get();
    let options = parse_options(cx.interaction.data.options());

    let target = if let Some(ResolvedValue::User(user, _)) = options.get("player") {
        if user.bot() || user.id.get() == spinner {
            return Err(PartyError::InvalidTarget);
        }
        user.id.get()
    } else if state.rating == Rating::Adult {
        return Err(PartyError::MissingOption("player"));
    } else {
        recent_target(&cx.ctx.http, cx.interaction.channel_id, spinner).await?
    };

    let (embed, components) =
        build(state, &cx.app.db, guild, cx.me.application_i64(), spinner, target)
            .await?;
    reply(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn again(state: &PartyState, cx: &ComponentCtx<'_>) -> Result<()> {
    if state.rating == Rating::Adult {
        return Err(RoundError::Ended.into());
    }
    let guild = guild_id(cx.interaction.guild_id)?;
    let spinner = cx.interaction.user.id.get();
    let target =
        recent_target(&cx.ctx.http, cx.interaction.channel_id, spinner).await?;
    let (embed, components) =
        build(state, &cx.app.db, guild, cx.me.application_i64(), spinner, target)
            .await?;
    reply_component(&cx.ctx.http, cx.interaction, embed, components).await
}
