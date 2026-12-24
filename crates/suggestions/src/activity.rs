use contracts::{Activity, ActivityCx, ActivityEvent, activity};
use jiff::Timestamp;
use serenity::all::{ChannelId, GuildId, MessageId, ThreadId, UserId};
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
pub(crate) async fn reward_author(
    cx: &ActivityCx<'_>,
    me: Identity,
    accepted: Accepted,
) {
    if let Err(error) = try_reward(cx, me, &accepted).await {
        warn!(
            ?error,
            thread_id = %accepted.thread,
            "could not tell who wrote the suggestion"
        );
    }
}

/// The starter message names the author. Its thread's owner doesn't: another member
/// can open the thread of a text channel suggestion before the bot does.
async fn try_reward(
    cx: &ActivityCx<'_>,
    me: Identity,
    accepted: &Accepted,
) -> serenity::Result<()> {
    let (channel, message) = accepted.starter;
    let starter = channel.widen().message(cx.http, message).await?;
    let bot = starter.author.bot() || starter.webhook_id.is_some();
    if is_rewarded(starter.author.id, bot, accepted.reviewer) {
        let event = suggestion_accepted(
            accepted.guild,
            me.slot,
            starter.author.id,
            accepted.thread,
        );
        activity::emit(cx, &[event]).await;
    }
    Ok(())
}
