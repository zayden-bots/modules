use async_trait::async_trait;
use contracts::umbrella::MODERATOR;
use jiff::SignedDuration;
use serenity::all::{
    CommandOptionType,
    Context,
    CreateCommandOption,
    CreateEmbed,
    CreateEmbedFooter,
    CreateMessage,
    EditInteractionResponse,
    GuildId,
    User,
    UserId,
};
use sqlx::PgPool;
use zayden_core::error::CoreError;
use zayden_core::{
    CommandFragment,
    CommandMetadata,
    HandlerError,
    InvocationCtx,
    Umbrella,
    jiff_to_serenity,
    optional_option,
    parse_options,
    required_option,
};

use super::moderator_metadata;
use crate::{
    BAN_POINTS,
    InfractionKind,
    NO_REASON,
    NewInfraction,
    REASON_MAX_CHARS,
    next_step,
    recent_points,
};

pub(super) struct Infraction;

#[async_trait]
impl CommandFragment for Infraction {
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
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "infraction",
            "Warn, mute, or ban a user",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::User,
                "user",
                "The user to warn, mute, or ban",
            )
            .required(true),
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "points",
                "The number of infractions to give the user",
            )
            .min_int_value(1),
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "reason",
                "The reason for the infraction",
            )
            .max_length(REASON_MAX_CHARS),
        )
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        cx.interaction.defer(&cx.ctx.http).await?;

        let guild_id = cx.interaction.guild_id.ok_or(CoreError::MissingGuildId)?;

        let mut options = parse_options(cx.options());

        let user: &User = required_option(&mut options, "user")?;
        let points: i32 = optional_option::<i64, _>(&mut options, "points")
            .unwrap_or(1)
            .try_into()
            .unwrap_or(i32::MAX);
        let reason =
            optional_option::<&str, _>(&mut options, "reason").unwrap_or(NO_REASON);

        let recent = recent_points(&cx.app.db, guild_id, user.id).await?;
        let permissions =
            cx.interaction.member().and_then(|member| member.permissions);
        let step = next_step(recent, points, permissions)?;

        let case = Case {
            ctx: cx.ctx,
            pool: &cx.app.db,
            guild_id,
            target: user,
            moderator: cx.interaction.user(),
            points,
            reason,
        };

        let mut embed = match step {
            ..=1 => warn(&case).await?,
            2 => mute(&case, SignedDuration::from_hours(1)).await?,
            3 => mute(&case, SignedDuration::from_hours(8)).await?,
            4 => mute(&case, SignedDuration::from_hours(28 * 24)).await?,
            _ => ban(&case).await?,
        };
        let total = recent.total().saturating_add(i64::from(points));
        if step < BAN_POINTS && total >= BAN_POINTS {
            embed = embed.footer(CreateEmbedFooter::new(
                "This adds up to a ban, which needs the Ban Members permission.",
            ));
        }

        cx.interaction
            .edit_response(&cx.ctx.http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }
}

struct Case<'a> {
    ctx: &'a Context,
    pool: &'a PgPool,
    guild_id: GuildId,
    target: &'a User,
    moderator: &'a User,
    points: i32,
    reason: &'a str,
}

impl Case<'_> {
    async fn record(&self, kind: InfractionKind) -> sqlx::Result<()> {
        NewInfraction {
            guild_id: self.guild_id,
            target_id: self.target.id,
            target_username: self.target.name.as_str(),
            kind,
            moderator_id: self.moderator.id,
            moderator_username: self.moderator.name.as_str(),
            points: self.points,
            reason: self.reason,
        }
        .record(self.pool)
        .await
    }
}

async fn warn(case: &Case<'_>) -> Result<CreateEmbed<'static>, HandlerError> {
    case.record(InfractionKind::Warn).await?;

    let guild_name = case.guild_id.to_partial_guild(&case.ctx.http).await?.name;
    let desc = if case.reason == NO_REASON {
        format!("You have been warned in {guild_name}.")
    } else {
        format!(
            "You have been warned in {guild_name} for the following reason:\n{}",
            case.reason
        )
    };

    let _ = send_user_message(case.ctx, case.target.id, InfractionKind::Warn, desc)
        .await;

    Ok(action_embed(case.target, "warned", case.reason))
}

async fn mute(
    case: &Case<'_>,
    duration: SignedDuration,
) -> Result<CreateEmbed<'static>, HandlerError> {
    let mut member = case.guild_id.member(&case.ctx.http, case.target.id).await?;

    let until = jiff::Timestamp::now()
        .checked_add(duration)
        .map_err(|e| CoreError::Other(e.to_string()))?;
    let until =
        jiff_to_serenity(until).map_err(|e| CoreError::Other(e.to_string()))?;
    member.disable_communication_until(&case.ctx.http, until).await?;

    case.record(InfractionKind::Mute).await?;

    let guild_name = case.guild_id.to_partial_guild(&case.ctx.http).await?.name;
    let duration_str = format_duration(duration);
    let desc = if case.reason == NO_REASON {
        format!("You have been muted in {guild_name} for {duration_str}.")
    } else {
        format!(
            "You have been muted in {guild_name} for {duration_str}\n{}",
            case.reason
        )
    };

    let _ = send_user_message(case.ctx, case.target.id, InfractionKind::Mute, desc)
        .await;

    Ok(action_embed(case.target, "muted", case.reason))
}

async fn ban(case: &Case<'_>) -> Result<CreateEmbed<'static>, HandlerError> {
    let member = case.guild_id.member(&case.ctx.http, case.target.id).await?;

    let guild_name = case.guild_id.to_partial_guild(&case.ctx.http).await?.name;
    let desc = if case.reason == NO_REASON {
        format!("You have been banned from {guild_name}.")
    } else {
        format!(
            "You have been banned from {guild_name} for the following reason:\n{}",
            case.reason
        )
    };

    let _ =
        send_user_message(case.ctx, case.target.id, InfractionKind::Ban, desc).await;

    member.ban(&case.ctx.http, 1, Some(case.reason)).await?;

    case.record(InfractionKind::Ban).await?;

    Ok(action_embed(case.target, "banned", case.reason))
}

async fn send_user_message(
    ctx: &Context,
    user_id: UserId,
    kind: InfractionKind,
    desc: impl Into<String>,
) -> Result<(), HandlerError> {
    let title = match kind {
        InfractionKind::Warn => "You have been warned",
        InfractionKind::Mute => "You have been muted",
        InfractionKind::Kick => "You have been kicked",
        InfractionKind::SoftBan => "You have been softbanned",
        InfractionKind::Ban => "You have been banned",
    };

    let embed = CreateEmbed::new().title(title).description(desc.into());

    user_id.direct_message(&ctx.http, CreateMessage::new().embed(embed)).await?;

    Ok(())
}

fn action_embed(
    target: &User,
    past_tense: &str,
    reason: &str,
) -> CreateEmbed<'static> {
    let mut embed =
        CreateEmbed::new().title(format!("{} has been {past_tense}", target.name));
    if reason != NO_REASON {
        embed = embed.description(reason.to_string());
    }
    embed
}

fn format_duration(duration: SignedDuration) -> String {
    const HOUR: i64 = 60 * 60;
    const DAY: i64 = 24 * HOUR;

    let secs = duration.as_secs();

    let days = secs / DAY;
    if days > 0 {
        return format!("{days} day{}", if days > 1 { "s" } else { "" });
    }

    let hours = secs / HOUR;
    format!("{hours} hour{}", if hours > 1 { "s" } else { "" })
}
