use rand::random_range;
use serenity::all::{
    ButtonStyle,
    CommandOptionType,
    CreateCommandOption,
    CreateComponent,
    CreateEmbed,
    GenericChannelId,
    GetMessages,
    GuildId,
    ResolvedValue,
};
use serenity::http::Http;
use zayden_app::applications::Slot;
use zayden_app::state::AppState;
use zayden_core::{
    Capabilities,
    ComponentCtx,
    InvocationCtx,
    as_i64,
    button,
    button_row,
    parse_options,
    reply,
    reply_component,
};

use super::{base_embed, subcommand};
use crate::custom_id::PartyId;
use crate::draw;
use crate::error::{PartyError, Result, RoundError};
use crate::fun::{event_candidates, fill_pair, spin_candidates};
use crate::gathering::attendees;
use crate::kind::PromptKind;
use crate::rating::Rating;
use crate::state::PartyState;

pub(super) fn definition(rating: Rating) -> CreateCommandOption<'static> {
    subcommand("spin", "Spin the bottle.").add_sub_option(
        CreateCommandOption::new(
            CommandOptionType::User,
            "player",
            "Who the bottle lands on",
        )
        .required(rating == Rating::Adult),
    )
}

struct Spot<'a> {
    app: &'a AppState,
    caps: &'a Capabilities,
    http: &'a Http,
    guild: GuildId,
    slot: Slot,
    channel: GenericChannelId,
}

/// Someone at the event running here, or else someone who wrote lately.
async fn target(spot: &Spot<'_>, spinner: u64) -> Result<u64> {
    let present =
        attendees(spot.app, spot.caps, spot.guild, spot.slot, spot.channel).await;
    let candidates = match event_candidates(&present, spinner) {
        Some(candidates) => candidates,
        None => recent_authors(spot.http, spot.channel, spinner).await?,
    };
    if candidates.is_empty() {
        return Err(PartyError::NoSpinTarget);
    }
    candidates
        .get(random_range(0..candidates.len()))
        .copied()
        .ok_or(PartyError::NoSpinTarget)
}

async fn recent_authors(
    http: &Http,
    channel: GenericChannelId,
    spinner: u64,
) -> Result<Vec<u64>> {
    let messages = match channel.messages(http, GetMessages::new().limit(50)).await {
        Ok(messages) => messages,
        Err(serenity::Error::Http(error))
            if error.status_code().is_some_and(|status| status.as_u16() == 403) =>
        {
            return Err(PartyError::NoChannelAccess);
        },
        Err(error) => return Err(error.into()),
    };
    Ok(spin_candidates(
        messages.iter().map(|m| (m.author.id.get(), m.author.bot())),
        spinner,
    ))
}

async fn build(
    state: &PartyState,
    pool: &sqlx::PgPool,
    guild: i64,
    slot: Slot,
    spinner: u64,
    target: u64,
) -> Result<(CreateEmbed<'static>, Vec<CreateComponent<'static>>)> {
    let prompt = draw::draw(state, pool, guild, slot, PromptKind::Spin).await?;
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
    let guild = cx.interaction.guild_id.ok_or(PartyError::GuildOnly)?;
    let spinner = cx.interaction.user().id.get();
    let options = parse_options(cx.options());

    let target = if let Some(ResolvedValue::User(user, _)) = options.get("player") {
        if user.bot() || user.id.get() == spinner {
            return Err(PartyError::InvalidTarget);
        }
        user.id.get()
    } else if state.rating == Rating::Adult {
        return Err(PartyError::MissingOption("player"));
    } else {
        let spot = Spot {
            app: &cx.app,
            caps: &cx.caps,
            http: &cx.ctx.http,
            guild,
            slot: cx.me.slot,
            channel: cx.interaction.channel_id,
        };
        target(&spot, spinner).await?
    };

    let (embed, components) =
        build(state, &cx.app.db, as_i64(guild.get()), cx.me.slot, spinner, target)
            .await?;
    reply(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn again(state: &PartyState, cx: &ComponentCtx<'_>) -> Result<()> {
    if state.rating == Rating::Adult {
        return Err(RoundError::Ended.into());
    }
    let guild = cx.interaction.guild_id.ok_or(PartyError::GuildOnly)?;
    let spinner = cx.interaction.user().id.get();
    let spot = Spot {
        app: &cx.app,
        caps: &cx.caps,
        http: &cx.ctx.http,
        guild,
        slot: cx.me.slot,
        channel: cx.interaction.channel_id,
    };
    let target = target(&spot, spinner).await?;
    let (embed, components) =
        build(state, &cx.app.db, as_i64(guild.get()), cx.me.slot, spinner, target)
            .await?;
    reply_component(&cx.ctx.http, cx.interaction, embed, components).await
}
