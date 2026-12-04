use jiff::Timestamp;
use serenity::all::{
    CommandOptionType,
    CreateAllowedMentions,
    CreateCommand,
    CreateCommandOption,
    CreateEmbed,
    EditInteractionResponse,
};
use zayden_core::{InvocationCtx, guild_command, optional_option, parse_options};

use crate::error::Result;
use crate::freegames::{self, Store};
use crate::state::DiscoverState;

pub(super) fn definition() -> CreateCommand<'static> {
    guild_command("freegames", "See games that are free to claim right now.")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "store",
                "Which store (default: all)",
            )
            .add_string_choice("All", "all")
            .add_string_choice("Steam", "steam")
            .add_string_choice("Epic Games Store", "epic")
            .add_string_choice("GOG", "gog"),
        )
}

async fn epic_text(
    state: &DiscoverState,
    cx: &InvocationCtx<'_>,
    now: Timestamp,
) -> Result<String> {
    match state.epic_offers(&cx.app.http, now).await {
        Ok(offers) if offers.current.iter().any(|game| game.ends > now) => {
            return Ok(freegames::epic_description(&offers, now));
        },
        Ok(_) => {
            tracing::warn!("epic listed no current free game; using GamerPower");
        },
        Err(error) => {
            tracing::warn!(?error, "epic fetch failed; using GamerPower");
        },
    }
    let items = state.giveaways(&cx.app.http, Store::Epic).await?;
    Ok(freegames::gamerpower_description(&items, Some("Epic Games Store giveaways")))
}

pub(super) async fn run(
    state: &DiscoverState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    let mut options = parse_options(cx.interaction.data.options());
    let store = optional_option::<&str, _>(&mut options, "store")
        .and_then(Store::from_choice)
        .unwrap_or(Store::All);

    cx.interaction.defer(&cx.ctx.http).await?;

    let now = Timestamp::now();
    let description = if store == Store::Epic {
        epic_text(state, cx, now).await?
    } else {
        let items = state.giveaways(&cx.app.http, store).await?;
        freegames::gamerpower_description(&items, None)
    };

    cx.interaction
        .edit_response(
            &cx.ctx.http,
            EditInteractionResponse::new()
                .embed(
                    CreateEmbed::new().title("Free games").description(description),
                )
                .allowed_mentions(CreateAllowedMentions::new()),
        )
        .await?;
    Ok(())
}
