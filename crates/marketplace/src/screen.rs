use std::time::Duration;

use jiff::Timestamp;
use serenity::all::{
    CreateAllowedMentions,
    CreateMessage,
    GuildId,
    GuildThread,
    Http,
    Message,
    MessageId,
};
use tracing::warn;
use zayden_core::mod_log::Entry;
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

use crate::access::is_on;
use crate::bot::Bot;
use crate::contact::redact;
use crate::flags::{self, Flag};
use crate::log::{self, thread_link};
use crate::state::MarketState;
use crate::{forum, store};

/// The event about a thread can come before its first message can be read.
const FIRST_MESSAGE: RetryBudget = RetryBudget::new(3, Duration::from_millis(500));

pub async fn screen(
    state: &MarketState,
    bot: Bot<'_>,
    message: &Message,
) -> Result<Screen, HandlerError> {
    let Some(guild) = message.guild_id else {
        return Ok(Screen::Pass);
    };
    let (guild_id, thread) = (as_i64(guild.get()), as_i64(message.channel_id.get()));
    if !state.owns(&bot.app.db, guild_id, bot.slot, thread).await? {
        return Ok(Screen::Pass);
    }
    if !message.author.bot() {
        let flagged =
            check(state, bot, guild, message).await.unwrap_or_else(|error| {
                warn!(?error, message = %message.id, "market reply not checked");
                false
            });
        if let Err(error) = note(state, bot, guild_id, message, flagged).await {
            warn!(?error, message = %message.id, "market reply not noted");
        }
    }
    Ok(Screen::Consumed)
}

async fn note(
    state: &MarketState,
    bot: Bot<'_>,
    guild: i64,
    message: &Message,
    flagged: bool,
) -> sqlx::Result<()> {
    let pool = &bot.app.db;
    let thread = as_i64(message.channel_id.get());
    let author = as_i64(message.author.id.get());
    let due = state.begin_note(thread, author);
    if let Some(lease) = due
        && let Err(error) =
            store::wrote(pool, thread, author, Timestamp::now()).await
    {
        state.end_note(thread, author, lease);
        return Err(error);
    }
    // Otherwise replies from while the bot was away would be skipped.
    if (due.is_some() || flagged) && state.has_read(guild, thread) {
        store::screened(pool, thread, as_i64(message.id.get())).await?;
    }
    Ok(())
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
        check(state, cx.into(), guild, message).await?;
    }
    Ok(())
}

pub(crate) async fn check(
    state: &MarketState,
    bot: Bot<'_>,
    guild: GuildId,
    message: &Message,
) -> Result<bool, HandlerError> {
    let found = flags::scan(&message.content);
    let version = message.edited_timestamp.map_or(0, |at| at.unix_timestamp());
    if found.is_empty() || !state.is_new_flag(message.id.get(), version) {
        return Ok(false);
    }
    let guild_id = as_i64(guild.get());
    let trial = bot.app.settings.market.get(guild_id).await?.trial_mode;
    let remove = found.iter().any(|flag| flag.removes());

    let title = if !remove {
        "Reply flagged"
    } else if trial {
        "Reply would be removed (trial mode)"
    } else if delete(bot.http, message).await {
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
    let mut conn = bot.app.db.acquire().await?;
    log::write(&mut conn, guild_id, bot.slot, &key, &entry).await?;
    Ok(true)
}

async fn delete(http: &Http, message: &Message) -> bool {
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
        || !is_on(&cx.app, guild, cx.me.slot).await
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
