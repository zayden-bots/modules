use contracts::{Activity, ActivityEvent, activity};
use jiff::Timestamp;
use serenity::all::{ChannelId, GuildId, Http, MessageId, ThreadId, UserId};
use sqlx::PgPool;
use tracing::warn;
use zayden_app::applications::Slot;
use zayden_core::Identity;

/// Bots earn nothing, and neither does accepting your own suggestion.
#[must_use]
pub fn is_rewarded(author: UserId, bot: bool, reviewer: UserId) -> bool {
    !bot && author != reviewer
}

#[must_use]
pub fn suggestion_accepted(
    guild: GuildId,
    slot: Slot,
    author: UserId,
    thread: ThreadId,
) -> ActivityEvent {
    ActivityEvent {
        guild,
        slot,
        user: author,
        at: Timestamp::now(),
        key: format!("suggestion:{thread}"),
        channel: Some(thread.widen()),
        announce: false,
        kind: Activity::SuggestionAccepted,
    }
}

pub(crate) struct Accepted {
    pub guild: GuildId,
    pub reviewer: UserId,
    pub thread: ThreadId,
    /// Where the starter message is.
    pub starter: (ChannelId, MessageId),
}

/// The suggestion is already accepted, so a failure here only costs the reward.
///
/// The starter message names the author. Its thread's owner doesn't: another member
/// can open the thread of a text channel suggestion before the bot does.
pub(crate) async fn reward_author(
    http: &Http,
    pool: &PgPool,
    me: Identity,
    accepted: Accepted,
) {
    let (channel, message) = accepted.starter;
    let starter = match channel.widen().message(http, message).await {
        Ok(starter) => starter,
        Err(error) => {
            warn!(
                ?error,
                thread_id = %accepted.thread,
                "could not tell who wrote the suggestion"
            );
            return;
        },
    };
    let bot = starter.author.bot() || starter.webhook_id.is_some();
    if !is_rewarded(starter.author.id, bot, accepted.reviewer) {
        return;
    }
    let event = suggestion_accepted(
        accepted.guild,
        me.slot,
        starter.author.id,
        accepted.thread,
    );
    let queued = match pool.acquire().await {
        Ok(mut conn) => activity::enqueue(&mut conn, &[event]).await,
        Err(error) => Err(error.into()),
    };
    if let Err(error) = queued {
        warn!(
            ?error,
            thread_id = %accepted.thread,
            "could not queue the suggestion's reward"
        );
    }
}
