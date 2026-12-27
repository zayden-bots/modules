use std::time::Duration;

use serenity::all::{
    CreateAllowedMentions,
    CreateMessage,
    GuildId,
    GuildThread,
    Message,
    MessageId,
};
use tracing::warn;
use zayden_app::state::AppState;
use zayden_core::retry::{RetryBudget, retry};
use zayden_core::{
    EventCtx,
    HandlerError,
    Screen,
    StaffLevel,
    as_i64,
    escape_markdown,
    is_staff,
};

use crate::contact::redact;
use crate::flags::{self, Flag};
use crate::log::{self, Entry, thread_link};
use crate::state::MarketState;
use crate::{ID, forum};

/// The event about a thread can come before its first message can be read.
const FIRST_MESSAGE: RetryBudget = RetryBudget::new(3, Duration::from_millis(500));

pub(crate) async fn screen(
    state: &MarketState,
    cx: &EventCtx<'_>,
    message: &Message,
) -> Result<Screen, HandlerError> {
    let Some(guild) = message.guild_id else {
        return Ok(Screen::Pass);
    };
    let (guild_id, thread) = (as_i64(guild.get()), as_i64(message.channel_id.get()));
    if !state.owns(&cx.app.db, guild_id, cx.me.slot, thread).await? {
        return Ok(Screen::Pass);
    }
    if !message.author.bot()
        && let Err(error) = check(state, cx, guild, message).await
    {
        warn!(?error, message = %message.id, "market reply not checked");
    }
    Ok(Screen::Consumed)
}

pub(crate) async fn edited(
    state: &MarketState,
    cx: &EventCtx<'_>,
    message: &Message,
) -> Result<(), HandlerError> {
    let Some(guild) = message.guild_id else {
        return Ok(());
    };
    if message.author.bot() || message.edited_timestamp.is_none() {
        return Ok(());
    }
    let (guild_id, thread) = (as_i64(guild.get()), as_i64(message.channel_id.get()));
    if state.owns(&cx.app.db, guild_id, cx.me.slot, thread).await? {
        check(state, cx, guild, message).await?;
    }
    Ok(())
}

async fn check(
    state: &MarketState,
    cx: &EventCtx<'_>,
    guild: GuildId,
    message: &Message,
) -> Result<(), HandlerError> {
    let found = flags::scan(&message.content);
    let version = message.edited_timestamp.map_or(0, |at| at.unix_timestamp());
    if found.is_empty() || !state.is_new_flag(message.id.get(), version) {
        return Ok(());
    }
    let guild_id = as_i64(guild.get());
    let trial = cx.app.settings.market.get(guild_id).await?.trial_mode;
    let remove = found.iter().any(|flag| flag.removes());

    let title = if !remove {
        "Reply flagged"
    } else if trial {
        "Reply would be removed (trial mode)"
    } else if delete(cx, message).await {
        "Reply removed"
    } else {
        "Reply to remove, but I couldn't"
    };
    let labels: Vec<_> = found.into_iter().map(Flag::label).collect();
    let thread = thread_link(guild_id, as_i64(message.channel_id.get()));
    let entry = Entry::new(title)
        .member("Member", as_i64(message.author.id.get()))
        .line("Message", format!("{thread}/{}", message.id))
        .line("Found", labels.join(", "))
        .quote(&redact(&message.content));
    let key = format!("flag:{}:{version}", message.id);
    let mut conn = cx.app.db.acquire().await?;
    log::write(&mut conn, guild_id, cx.me.slot, &key, &entry).await?;
    Ok(())
}

async fn delete(cx: &EventCtx<'_>, message: &Message) -> bool {
    let http = &cx.ctx.http;
    if let Err(error) = message.channel_id.delete_message(http, message.id).await
        && !forum::is_gone(&error)
    {
        warn!(?error, message = %message.id, "market reply not removed");
        return false;
    }
    let author = message.author.id;
    let notice = CreateMessage::new()
        .content(format!(
            "<@{author}>, I removed your message because it had an email address in it. Everyone can read this thread, so share it in a DM."
        ))
        .allowed_mentions(CreateAllowedMentions::new().users(vec![author]));
    if let Err(error) = message.channel_id.send_message(http, notice).await {
        warn!(?error, message = %message.id, "author of a removed reply not told");
    }
    true
}

async fn module_on(app: &AppState, cx: &EventCtx<'_>, guild: i64) -> bool {
    match app.modules.states(guild, cx.me.slot).await {
        Ok(states) => states.get(ID) != Some(&false),
        Err(error) => {
            warn!(?error, guild, "module state not read, market forum left alone");
            false
        },
    }
}

async fn is_moderator(
    cx: &EventCtx<'_>,
    thread: &GuildThread,
) -> serenity::Result<bool> {
    let http = &cx.ctx.http;
    let guild = thread.base.guild_id;
    let member = http.get_member(guild, thread.owner_id).await?;
    let permissions =
        guild.to_partial_guild(http).await?.member_permissions(&member);
    Ok(is_staff(Some(permissions), StaffLevel::Moderator))
}

pub(crate) async fn thread_created(
    cx: &EventCtx<'_>,
    thread: &GuildThread,
) -> Result<(), HandlerError> {
    let guild = as_i64(thread.base.guild_id.get());
    if thread.owner_id == cx.me.user_id {
        return Ok(());
    }
    let Some(settings) = cx.app.settings.market.try_get(guild).await? else {
        return Ok(());
    };
    if settings.forum_id != Some(as_i64(thread.parent_id.get()))
        || !module_on(&cx.app, cx, guild).await
        || is_moderator(cx, thread).await?
    {
        return Ok(());
    }

    let http = &cx.ctx.http;
    let first = MessageId::new(thread.id.get());
    let channel = thread.id.widen();
    let text = retry(FIRST_MESSAGE, |_| true, || channel.message(http, first))
        .await
        .map_or_else(
            |_| "The text couldn't be read.".to_owned(),
            |message| escape_markdown(&redact(&message.content)),
        );
    let title = if settings.trial_mode {
        "Post without the form, would be removed (trial mode)"
    } else {
        match channel.delete(http, Some("Posts here are made with the panel")).await
        {
            Ok(_) => "Post without the form removed",
            Err(error) => {
                warn!(?error, %thread.id, "market post without the form not removed");
                "Post without the form, but I couldn't remove it"
            },
        }
    };
    let entry = Entry::new(title)
        .member("Member", as_i64(thread.owner_id.get()))
        .line("Title", escape_markdown(&redact(&thread.base.name)))
        .line("Fix", "Run `/admin market` to see which permission is wrong.")
        .body(&text);
    let key = format!("foreign:{}", thread.id);
    let mut conn = cx.app.db.acquire().await?;
    log::write(&mut conn, guild, cx.me.slot, &key, &entry).await?;
    Ok(())
}
