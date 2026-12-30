use std::collections::HashMap;

use async_trait::async_trait;
use contracts::umbrella::MODERATOR;
use jiff::{SignedDuration, Timestamp};
use serenity::all::{
    CommandOptionType,
    CreateCommandOption,
    CreateEmbed,
    CreateMessage,
    EditInteractionResponse,
    GuildId,
    Http,
    Mentionable,
    ResolvedValue,
    User,
};
use zayden_app::mod_log::Source;
use zayden_app::restrictions::{self, Action, NewRestriction};
use zayden_core::error::CoreError;
use zayden_core::{
    CommandFragment,
    CommandMetadata,
    HandlerError,
    InvocationCtx,
    Umbrella,
    as_i64,
    mod_log,
    optional_option,
    parse_options,
    parse_subcommand,
    required_option,
};

use super::moderator_metadata;
use crate::REASON_MAX_CHARS;
use crate::restrictions::{label, lifted_entry, list, notice, restricted_entry};

const MAX_DAYS: i64 = 365;

type Options<'a> = HashMap<&'a str, ResolvedValue<'a>>;

pub(super) struct Restrict;

#[async_trait]
impl CommandFragment for Restrict {
    fn umbrella(&self) -> &'static Umbrella {
        &MODERATOR
    }

    fn module(&self) -> Option<&'static str> {
        Some("moderation")
    }

    fn metadata(&self) -> CommandMetadata {
        moderator_metadata()
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        let add = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "add",
            "Stop a member from using one feature",
        )
        .add_sub_option(user_option("The member to restrict"))
        .add_sub_option(action_option("What to take away"))
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "days",
                "How many days it lasts. Leave out to keep it until you lift it",
            )
            .min_int_value(1)
            .max_int_value(MAX_DAYS),
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "reason",
                "The reason, which the member is told",
            )
            .max_length(REASON_MAX_CHARS),
        );

        let remove = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "remove",
            "Lift a restriction",
        )
        .add_sub_option(user_option("The restricted member"))
        .add_sub_option(action_option("What to give back"));

        let list = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "list",
            "Show what a member is restricted from",
        )
        .add_sub_option(user_option("The member to look up"));

        CreateCommandOption::new(
            CommandOptionType::SubCommandGroup,
            "restrict",
            "Take one feature away from a member",
        )
        .add_sub_option(add)
        .add_sub_option(remove)
        .add_sub_option(list)
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        cx.interaction.defer(&cx.ctx.http).await?;

        let guild = cx.interaction.guild_id.ok_or(CoreError::MissingGuildId)?;
        let (name, sub_options) = parse_subcommand(cx.options())?;
        let mut options = parse_options(sub_options);
        let user: &User = required_option(&mut options, "user")?;

        let embed = match name {
            "add" => add(cx, guild, user, &mut options).await?,
            "remove" => remove(cx, guild, user, &mut options).await?,
            "list" => show(cx, guild, user).await?,
            other => {
                return Err(HandlerError::from_respond(CoreError::Other(format!(
                    "unexpected restrict subcommand: {other}"
                ))));
            },
        };

        cx.interaction
            .edit_response(&cx.ctx.http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }
}

fn user_option(description: &'static str) -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::User, "user", description)
        .required(true)
}

fn action_option(description: &'static str) -> CreateCommandOption<'static> {
    Action::ALL.into_iter().fold(
        CreateCommandOption::new(CommandOptionType::String, "action", description)
            .required(true),
        |option, action| option.add_string_choice(label(action), action.as_str()),
    )
}

fn action(options: &mut Options<'_>) -> Result<Action, HandlerError> {
    let key: &str = required_option(options, "action")?;
    Action::parse(key).ok_or_else(|| {
        HandlerError::from_respond(CoreError::Other(format!(
            "unknown restriction: {key}"
        )))
    })
}

async fn add(
    cx: &InvocationCtx<'_>,
    guild: GuildId,
    user: &User,
    options: &mut Options<'_>,
) -> Result<CreateEmbed<'static>, HandlerError> {
    let action = action(options)?;
    let reason: Option<&str> = optional_option(options, "reason");
    let until = optional_option::<i64, _>(options, "days")
        .map(|days| {
            Timestamp::now().checked_add(SignedDuration::from_hours(days * 24))
        })
        .transpose()
        .map_err(|e| CoreError::Other(e.to_string()))?;

    let (guild_id, id) = (as_i64(guild.get()), as_i64(user.id.get()));
    let by = as_i64(cx.interaction.user().id.get());
    let mut tx = cx.app.db.begin().await?;
    restrictions::restrict(&mut tx, &NewRestriction {
        guild: guild_id,
        user: id,
        action,
        by,
        reason,
        until,
    })
    .await?;
    let member = (id, user.name.as_str());
    let post = restricted_entry(member, by, action, until, reason).post();
    let key = format!("restrict:{}", cx.interaction.id);
    let (slot, source) = (cx.me.slot, Source::Infractions);
    mod_log::write(&mut tx, guild_id, slot, source, &key, post).await?;
    tx.commit().await?;

    let mut text =
        notice(&user.mention().to_string(), "this server", action, until, reason);
    if tell(&cx.ctx.http, guild, user, action, until, reason).await.is_err() {
        text.push_str("\nI couldn't message them about it.");
    }
    Ok(CreateEmbed::new()
        .title(format!("{} has been restricted", user.name))
        .description(text))
}

async fn tell(
    http: &Http,
    guild: GuildId,
    user: &User,
    action: Action,
    until: Option<Timestamp>,
    reason: Option<&str>,
) -> serenity::Result<()> {
    let server = guild.to_partial_guild(http).await?.name;
    let embed = CreateEmbed::new()
        .title("You have been restricted")
        .description(notice("You", &server, action, until, reason));
    user.id.direct_message(http, CreateMessage::new().embed(embed)).await?;
    Ok(())
}

async fn remove(
    cx: &InvocationCtx<'_>,
    guild: GuildId,
    user: &User,
    options: &mut Options<'_>,
) -> Result<CreateEmbed<'static>, HandlerError> {
    let action = action(options)?;
    let (guild, id) = (as_i64(guild.get()), as_i64(user.id.get()));
    let mut tx = cx.app.db.begin().await?;
    let lifted = restrictions::lift(&mut *tx, guild, id, action).await?;
    if lifted {
        let by = as_i64(cx.interaction.user().id.get());
        let post = lifted_entry((id, user.name.as_str()), by, action).post();
        let key = format!("lift:{}", cx.interaction.id);
        let (slot, source) = (cx.me.slot, Source::Infractions);
        mod_log::write(&mut tx, guild, slot, source, &key, post).await?;
    }
    tx.commit().await?;

    let title = if lifted {
        format!("Restriction lifted for {}", user.name)
    } else {
        format!("{} wasn't restricted from this", user.name)
    };
    Ok(CreateEmbed::new().title(title).description(label(action)))
}

async fn show(
    cx: &InvocationCtx<'_>,
    guild: GuildId,
    user: &User,
) -> Result<CreateEmbed<'static>, HandlerError> {
    let (guild, id) = (as_i64(guild.get()), as_i64(user.id.get()));
    let found = restrictions::of_member(&cx.app.db, guild, id).await?;

    let description = if found.is_empty() {
        "Nothing is restricted.".to_owned()
    } else {
        list(&found)
    };
    Ok(CreateEmbed::new()
        .title(format!("Restrictions for {}", user.name))
        .description(description))
}
