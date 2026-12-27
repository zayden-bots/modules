use std::collections::{BTreeSet, HashSet};
use std::time::Duration;

use serenity::all::{
    GetMessages,
    Guild,
    GuildId,
    GuildThread,
    Http,
    MessageId,
    UserId,
};
use tracing::{info, warn};
use zayden_app::reputation::Member;
use zayden_core::retry::{RetryBudget, retry, retry_transient};
use zayden_core::{HandlerError, as_i64, as_u64, serenity_to_jiff};

use crate::access::is_on;
use crate::bot::Bot;
use crate::forum::{has_left, is_gone, thread_id, user_id};
use crate::state::MarketState;
use crate::store::{self, CloseReason, Reachable};
use crate::{close, screen};

const TRIES: RetryBudget = RetryBudget::new(3, Duration::from_secs(1));
/// The most Discord returns at once.
const PAGE: u8 = 100;

pub async fn run(
    state: &MarketState,
    bot: Bot<'_>,
    guild: &Guild,
) -> Result<(), HandlerError> {
    let id = as_i64(guild.id.get());
    state.fall_behind(id);
    let posts =
        retry(TRIES, |_| true, || store::reachable(&bot.app.db, id, bot.slot))
            .await?;

    let mut unread = HashSet::new();
    if !posts.is_empty() {
        close_left(bot, guild, &posts).await;
        let on = is_on(bot.app, id, bot.slot).await;
        for post in &posts {
            let known = guild.threads.get(&thread_id(post.thread));
            if let Err(error) = follow(state, bot, guild.id, known, post, on).await {
                warn!(?error, listing = post.listing, "market post not caught up");
                unread.insert(post.thread);
            }
        }
        info!(guild = id, posts = posts.len(), "market posts caught up");
    }
    state.catch_up(id, unread);
    Ok(())
}

async fn close_left(bot: Bot<'_>, guild: &Guild, posts: &[Reachable]) {
    let owners: BTreeSet<i64> =
        posts.iter().filter(|post| post.live).map(|post| post.owner).collect();
    for owner in owners {
        let user = user_id(owner);
        // Discord leaves out some members of a large server.
        if guild.members.contains_key(&user)
            || !is_missing(bot.http, guild.id, user).await
        {
            continue;
        }
        let member =
            Member { guild: as_i64(guild.id.get()), slot: bot.slot, user: owner };
        if let Err(error) =
            close::all_of(&bot.app.db, member, CloseReason::Left).await
        {
            warn!(?error, owner, "posts of a member who left not closed");
        }
    }
}

async fn is_missing(http: &Http, guild: GuildId, user: UserId) -> bool {
    match retry_transient(TRIES, || http.get_member(guild, user)).await {
        Ok(_) => false,
        Err(error) if has_left(&error) => true,
        Err(error) => {
            warn!(?error, %user, "owner of a market post not looked up");
            false
        },
    }
}

pub(crate) async fn follow(
    state: &MarketState,
    bot: Bot<'_>,
    guild: GuildId,
    known: Option<&GuildThread>,
    post: &Reachable,
    on: bool,
) -> Result<(), HandlerError> {
    let http = bot.http;
    let id = thread_id(post.thread);
    let last = if let Some(thread) = known {
        thread.base.last_message_id
    } else {
        // Archived, or gone.
        match retry_transient(TRIES, || http.get_channel(id.widen())).await {
            Ok(channel) => {
                channel.thread().and_then(|thread| thread.base.last_message_id)
            },
            Err(error) if is_gone(&error) => {
                if post.live {
                    let reason = CloseReason::Deleted;
                    close::one(&bot.app.db, post.listing, reason).await?;
                }
                return Ok(());
            },
            Err(error) => return Err(error.into()),
        }
    };
    if on && last.is_some_and(|last| as_i64(last.get()) > post.screened_to) {
        read(state, bot, guild, post).await?;
    }
    Ok(())
}

async fn read(
    state: &MarketState,
    bot: Bot<'_>,
    guild: GuildId,
    post: &Reachable,
) -> Result<(), HandlerError> {
    let (http, pool) = (bot.http, &bot.app.db);
    let channel = thread_id(post.thread).widen();
    let mut after = post.screened_to;
    loop {
        let page =
            GetMessages::new().after(MessageId::new(as_u64(after))).limit(PAGE);
        let mut messages =
            retry_transient(TRIES, || channel.messages(http, page)).await?;
        messages.sort_unstable_by_key(|message| message.id);
        let Some(last) = messages.last() else {
            break;
        };
        after = as_i64(last.id.get());

        for message in messages.iter().filter(|message| !message.author.bot()) {
            screen::check(state, bot, guild, message).await?;
        }
        let owner = user_id(post.owner);
        let by_owner = messages.iter().rfind(|message| message.author.id == owner);
        if let Some(at) = by_owner
            .and_then(|message| serenity_to_jiff(&message.id.created_at()).ok())
        {
            store::wrote(pool, post.thread, post.owner, at).await?;
        }
        store::screened(pool, post.thread, after).await?;
        if messages.len() < usize::from(PAGE) {
            break;
        }
    }
    Ok(())
}
