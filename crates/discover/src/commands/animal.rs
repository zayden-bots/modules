use serenity::all::{
    CommandOptionType,
    CreateCommand,
    CreateCommandOption,
    CreateEmbed,
    CreateEmbedFooter,
    EditInteractionResponse,
};
use zayden_core::{InvocationCtx, guild_command, optional_option, parse_options};

use crate::animal::{self, Animal};
use crate::error::{DiscoverError, Result};
use crate::fetch;

pub(super) fn definition() -> CreateCommand<'static> {
    let kind = Animal::ALL.into_iter().fold(
        CreateCommandOption::new(CommandOptionType::String, "kind", "Which animal")
            .required(true),
        |option, animal| option.add_string_choice(animal.label(), animal.choice()),
    );
    guild_command("animal", "Get a random animal picture.").add_option(kind)
}

pub(super) async fn run(cx: &InvocationCtx<'_>) -> Result<()> {
    let mut options = parse_options(cx.interaction.data.options());
    let animal = optional_option::<&str, _>(&mut options, "kind")
        .and_then(Animal::from_choice)
        .ok_or(DiscoverError::MissingOption("kind"))?;

    cx.interaction.defer(&cx.ctx.http).await?;

    let url = match fetch::get(&cx.app.http, animal.endpoint(), animal::MAX_BODY)
        .await
        .and_then(|fetched| animal::parse(animal, &fetched.body))
    {
        Ok(url) => url,
        Err(error) => {
            tracing::warn!(
                ?error,
                provider = animal.provider(),
                "animal fetch failed"
            );
            return Err(DiscoverError::fetch(animal.provider(), error));
        },
    };

    let embed = CreateEmbed::new().title(animal.title()).image(url, None).footer(
        CreateEmbedFooter::new(format!("Picture from {}", animal.provider())),
    );
    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().embed(embed))
        .await?;
    Ok(())
}
