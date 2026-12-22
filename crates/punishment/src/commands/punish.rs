use std::collections::HashMap;

use jiff::SignedDuration;
use serenity::all::{
    ChannelId,
    CommandOptionType,
    CreateCommand,
    CreateCommandOption,
    EditInteractionResponse,
    GuildId,
    PartialMember,
    ResolvedValue,
    ThreadId,
    User,
};
use zayden_core::{
    InvocationCtx,
    StaffLevel,
    after_now,
    as_i64,
    as_u64,
    display_name,
    guild_command,
    is_staff,
    optional_option,
    parse_options,
    parse_subcommand,
    required_option,
};

use crate::error::{PunishmentError, Result};
use crate::lines::{MAX_HOURS, MAX_LINE_CHARS, MAX_TIMES, validate_line};
use crate::state::PunishmentState;
use crate::store::{self, NewLines, Outcome};
use crate::{embeds, report, thread};

pub(crate) const NAME: &str = "punish";

const DEFAULT_HOURS: i32 = 24;
const MAX_REASON_CHARS: u16 = 300;

type Options<'a> = HashMap<&'a str, ResolvedValue<'a>>;

pub(crate) fn definition() -> CreateCommand<'static> {
    let user = |description, required| {
        CreateCommandOption::new(CommandOptionType::User, "user", description)
            .required(required)
    };

    guild_command(NAME, "Punish someone, or see how they're getting on")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "lines",
                "Make someone write a line over and over",
            )
            .add_sub_option(user("Who has it coming", true))
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "line",
                    "What they have to write",
                )
                .max_length(MAX_LINE_CHARS)
                .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "times",
                    "How many times they have to write it",
                )
                .min_int_value(1)
                .max_int_value(i64::from(MAX_TIMES))
                .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "deadline",
                    "Hours they have to finish; 24 if you leave it empty",
                )
                .min_int_value(1)
                .max_int_value(i64::from(MAX_HOURS)),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "reason",
                    "What they did",
                )
                .max_length(MAX_REASON_CHARS),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "status",
                "See how far along someone is",
            )
            .add_sub_option(user("Leave empty to check yourself", false)),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "cancel",
                "Call a punishment off",
            )
            .add_sub_option(user("Who to let off", true)),
        )
}

pub(crate) async fn run(
    state: &PunishmentState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    let guild = cx.interaction.guild_id.ok_or(PunishmentError::GuildOnly)?;
    let (name, options) = parse_subcommand(cx.options())?;
    let options = parse_options(options);

    cx.interaction.defer_ephemeral(&cx.ctx.http).await?;
    let response = match name {
        "lines" => lines(state, cx, guild, options).await?,
        "status" => status(state, cx, guild, options).await?,
        "cancel" => cancel(state, cx, guild, options).await?,
        _ => return Err(PunishmentError::UnknownSubcommand(name.to_owned())),
    };
    cx.interaction.edit_response(&cx.ctx.http, response).await?;
    Ok(())
}

async fn can_punish(
    state: &PunishmentState,
    cx: &InvocationCtx<'_>,
    guild: GuildId,
) -> Result<bool> {
    let settings =
        state.settings(&cx.app.db, as_i64(guild.get()), cx.me.slot).await?;
    Ok(cx
        .interaction
        .member
        .as_ref()
        .is_some_and(|member| settings.can_punish(guild, &member.roles)))
}

async fn lines(
    state: &PunishmentState,
    cx: &InvocationCtx<'_>,
    guild: GuildId,
    mut options: Options<'_>,
) -> Result<EditInteractionResponse<'static>> {
    let pool = &cx.app.db;
    let http = &cx.ctx.http;
    let guild_id = as_i64(guild.get());

    let settings = state.settings(pool, guild_id, cx.me.slot).await?;
    let channel = settings
        .channel_id
        .filter(|_| settings.role_id.is_some())
        .map(|id| ChannelId::new(as_u64(id)))
        .ok_or(PunishmentError::NotSetUp)?;
    if !can_punish(state, cx, guild).await? {
        return Err(PunishmentError::NotAllowed);
    }

    let (user, member): (&User, Option<&PartialMember>) =
        required_option(&mut options, "user")?;
    if user.bot() {
        return Err(PunishmentError::TargetIsBot);
    }
    let member = member.ok_or(PunishmentError::TargetNotHere)?;
    let line = validate_line(required_option(&mut options, "line")?)?;
    let times = bounded(required_option(&mut options, "times")?, MAX_TIMES)
        .ok_or(PunishmentError::BadTimes)?;
    let hours = optional_option::<i64, _>(&mut options, "deadline")
        .map_or(Some(DEFAULT_HOURS), |hours| bounded(hours, MAX_HOURS))
        .ok_or(PunishmentError::BadDeadline)?;

    let id = store::create(pool, &NewLines {
        slot: cx.me.slot,
        guild_id,
        user_id: as_i64(user.id.get()),
        issuer_id: as_i64(cx.interaction.user.id.get()),
        line: &line,
        times,
        reason: optional_option(&mut options, "reason"),
        due_at: after_now(SignedDuration::from_hours(i64::from(hours))),
    })
    .await?;

    let thread = match thread::create(
        http,
        channel,
        display_name(user, member.nick.as_deref()),
    )
    .await
    {
        Ok(thread) => thread,
        Err(error) => {
            store::discard(pool, id).await?;
            return Err(error);
        },
    };
    let opened = async {
        store::set_thread(pool, id, as_i64(thread.get())).await?;
        thread::fill(http, pool, channel, thread, id).await?;
        // Last, so an older load still running can't overwrite this one.
        state.refresh(pool, guild_id, cx.me.slot).await.map(drop)
    }
    .await;
    if let Err(error) = opened {
        // Discarded first, so deleting the thread isn't taken for a cancellation.
        let discarded = store::discard(pool, id).await;
        thread::delete(http, thread).await;
        state.forget(guild_id, cx.me.slot).await;
        discarded?;
        return Err(error);
    }

    Ok(EditInteractionResponse::new().content(format!(
        "Done. <@{}> has {times} lines to write in <#{thread}>.",
        user.id
    )))
}

async fn status(
    state: &PunishmentState,
    cx: &InvocationCtx<'_>,
    guild: GuildId,
    mut options: Options<'_>,
) -> Result<EditInteractionResponse<'static>> {
    let me = cx.interaction.user.id;
    let user =
        optional_option::<&User, _>(&mut options, "user").map_or(me, |user| user.id);
    if user != me && !can_punish(state, cx, guild).await? {
        return Err(PunishmentError::NotAllowed);
    }

    let punishment = store::active_for(
        &cx.app.db,
        as_i64(guild.get()),
        cx.me.slot,
        as_i64(user.get()),
    )
    .await?
    .ok_or(PunishmentError::NothingActive)?;
    Ok(EditInteractionResponse::new().embed(embeds::status(&punishment)))
}

async fn cancel(
    state: &PunishmentState,
    cx: &InvocationCtx<'_>,
    guild: GuildId,
    mut options: Options<'_>,
) -> Result<EditInteractionResponse<'static>> {
    let pool = &cx.app.db;
    let guild_id = as_i64(guild.get());
    let user: &User = required_option(&mut options, "user")?;

    let permissions =
        cx.interaction.member.as_ref().and_then(|member| member.permissions);
    let manager = is_staff(permissions, StaffLevel::Manager);
    let punishment =
        store::active_for(pool, guild_id, cx.me.slot, as_i64(user.id.get())).await?;
    let me = as_i64(cx.interaction.user.id.get());
    let is_issuer = punishment.as_ref().is_some_and(|p| p.issuer_id == me);

    if !manager && !is_issuer && !can_punish(state, cx, guild).await? {
        return Err(PunishmentError::NotAllowed);
    }
    let punishment = punishment.ok_or(PunishmentError::NothingActive)?;
    if !manager && !is_issuer {
        return Err(PunishmentError::NotIssuer);
    }
    if !store::cancel(pool, punishment.id, !is_issuer).await? {
        return Err(PunishmentError::NothingActive);
    }
    state.forget(guild_id, cx.me.slot).await;

    if !is_issuer {
        report::deliver_one(&cx.ctx.http, pool, cx.me, punishment.id).await;
    } else if let Some(id) = punishment.thread_id {
        let content =
            embeds::sign_off(Outcome::Cancelled, punishment.done, punishment.target);
        thread::close(&cx.ctx.http, ThreadId::new(as_u64(id)), content, None).await;
    }
    Ok(EditInteractionResponse::new()
        .content(format!("Called off. <@{}> is free to go.", user.id)))
}

fn bounded(value: i64, max: i32) -> Option<i32> {
    i32::try_from(value).ok().filter(|value| (1..=max).contains(value))
}
