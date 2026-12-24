use contracts::{Activity, ActivityEvent};
use jiff::Timestamp;
use serenity::all::{GenericChannelId, GuildId, MessageId, UserId};
use zayden_app::applications::Slot;

use crate::store::Verdict;

#[derive(Debug, Clone, Copy)]
pub struct CountMessage {
    pub guild: GuildId,
    pub channel: GenericChannelId,
    pub message: MessageId,
    pub author: UserId,
    pub bot: bool,
}

/// `None` unless a person counted correctly.
#[must_use]
pub fn counted(
    sent: CountMessage,
    slot: Slot,
    verdict: &Verdict,
) -> Option<ActivityEvent> {
    let correct =
        matches!(verdict, Verdict::Counted { .. } | Verdict::Completed { .. });
    (correct && !sent.bot).then(|| ActivityEvent {
        guild: sent.guild,
        slot,
        user: sent.author,
        at: Timestamp::now(),
        key: format!("count:{}", sent.message),
        channel: Some(sent.channel),
        announce: false,
        kind: Activity::Counted,
    })
}
