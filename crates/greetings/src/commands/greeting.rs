use rand::rng;
use rand::seq::IndexedRandom;
use secrecy::ExposeSecret;
use serenity::all::{
    CommandOptionType,
    CreateAllowedMentions,
    CreateAttachment,
    CreateCommand,
    CreateCommandOption,
    EditInteractionResponse,
    User,
    UserId,
};
use zayden_app::config::GreetingsSettingsRow;
use zayden_app::entitlement::Feature;
use zayden_core::{
    InvocationCtx,
    feature_tier,
    optional_option,
    parse_options,
    parse_subcommand,
};

use crate::attachment;
use crate::cooldown::{COOLDOWNS, Verdict};
use crate::error::{GreetingsError, Result};
use crate::images::GreetingImage;
use crate::kind::GreetingKind;
use crate::settings::{GreetingsConfig, GreetingsSettings, GreetingsStore};
use crate::variables::{Values, compose};

async fn check_cooldown(
    cx: &InvocationCtx<'_>,
    config: &GreetingsConfig,
) -> Result<()> {
    let Some(guild_id) = cx.interaction.guild_id else {
        return Err(GreetingsError::GuildOnly);
    };

    let tier = feature_tier(
        &cx.ctx.http,
        &cx.app.entitlements,
        Feature::Greetings,
        cx.interaction.user().id,
        Some(guild_id),
    )
    .await;
    let limits = config.cooldowns.clamp_to(GreetingsSettingsRow::floors_for(tier));

    match COOLDOWNS.check_and_record(guild_id, cx.interaction.user().id, limits) {
        Verdict::Allowed => Ok(()),
        Verdict::UserWait(secs) => Err(GreetingsError::UserCooldown(secs)),
        Verdict::GuildWait(secs) => Err(GreetingsError::GuildCooldown(secs)),
    }
}

async fn attach(
    cx: &InvocationCtx<'_>,
    url: &str,
    kind: GreetingKind,
) -> Option<CreateAttachment<'static>> {
    match attachment::fetch(
        &cx.app.http,
        cx.app.discord_token.expose_secret(),
        url,
        kind,
    )
    .await
    {
        Ok(attachment) => Some(attachment),
        Err(error) => {
            tracing::warn!(
                url,
                %error,
                "greeting image could not be attached; sending text only"
            );
            None
        },
    }
}

pub async fn run(cx: &InvocationCtx<'_>, store: &GreetingsStore) -> Result<()> {
    let interaction = cx.interaction;
    let http = &cx.ctx.http;
    let guild_id = interaction.guild_id.ok_or(GreetingsError::GuildOnly)?;

    let (name, sub_options) = parse_subcommand(interaction.data.options())?;
    let kind = GreetingKind::parse(name)?;

    interaction.defer(http).await?;

    let config = GreetingsSettings::get(store, guild_id).await?;

    check_cooldown(cx, &config).await?;

    let mut options = parse_options(sub_options);

    let target = optional_option::<(&User, _), _>(&mut options, "user")
        .map_or_else(|| interaction.user(), |(user, _)| user);

    let images = GreetingImage::list(&cx.app.db, guild_id, kind).await?;

    let image = {
        let mut rng = rng();
        images.choose(&mut rng).map(|image| image.url.clone())
    };

    let attachment = match image.as_deref() {
        None => None,
        Some(url) => attach(cx, url, kind).await,
    };

    let template = match (config.message_for(kind), attachment.as_ref()) {
        (Some(message), _) => Some(message),
        (None, None) => Some(kind.default_message()),
        (None, Some(_)) => None,
    };

    let content = match template {
        Some(template) => {
            let values = Values::load(
                template, &cx.app.db, &cx.caps, cx.me.slot, guild_id, target.id,
            )
            .await;

            Some(compose(template, kind, target.id, interaction.user().id, &values))
        },
        None => None,
    };

    let mut response = reply(content, target.id);

    if let Some(attachment) = attachment {
        response = response.new_attachment(attachment);
    }

    interaction.edit_response(http, response).await?;

    Ok(())
}

/// The reply pings nobody but the person greeted.
pub fn reply(
    content: Option<String>,
    target: UserId,
) -> EditInteractionResponse<'static> {
    let response = EditInteractionResponse::new()
        .allowed_mentions(CreateAllowedMentions::new().users(vec![target]));

    match content {
        Some(content) => response.content(content),
        None => response,
    }
}

fn subcommand<'a>(kind: GreetingKind) -> CreateCommandOption<'a> {
    CreateCommandOption::new(
        CommandOptionType::SubCommand,
        kind.subcommand_name(),
        kind.subcommand_description(),
    )
    .add_sub_option(CreateCommandOption::new(
        CommandOptionType::User,
        "user",
        "Who to greet (defaults to you)",
    ))
}

pub fn register<'a>() -> CreateCommand<'a> {
    CreateCommand::new("good")
        .description("Wish someone a good morning or good night")
        .add_option(subcommand(GreetingKind::Morning))
        .add_option(subcommand(GreetingKind::Night))
}
