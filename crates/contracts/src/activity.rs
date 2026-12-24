use async_trait::async_trait;
use jiff::Timestamp;
use serenity::all::{GenericChannelId, GuildId, Http, UserId};
use tracing::error;
use zayden_app::applications::Slot;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, Scope};

use crate::ContractError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Game {
    Arcade,
    Jellyfin,
    Chess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Activity {
    AnswerCorrect,
    GameWon(Game),
    Counted,
    /// Time spent talking with others, not merely connected.
    VoiceTime {
        minutes: u16,
    },
    TicketSolved,
    SuggestionAccepted,
}

/// Something a member did that other modules may reward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityEvent {
    pub guild: GuildId,
    pub slot: Slot,
    pub user: UserId,
    pub at: Timestamp,
    /// Names what happened, such as `trivia:812`, so a retry is recognised.
    pub key: String,
    /// Where it happened, when it happened in one channel.
    pub channel: Option<GenericChannelId>,
    /// Whether a sink may post in that channel.
    pub announce: bool,
    pub kind: Activity,
}

#[derive(Clone, Copy)]
pub struct ActivityCx<'a> {
    pub http: &'a Http,
    pub app: &'a AppState,
    pub caps: &'a Capabilities,
}

#[async_trait]
pub trait ActivitySink: Send + Sync {
    fn wants(&self, kind: Activity) -> bool;

    async fn on_activity(
        &self,
        cx: &ActivityCx<'_>,
        ev: &ActivityEvent,
    ) -> Result<(), ContractError>;
}

/// Tells every enabled sink. Call it after the producer's own transaction commits:
/// sinks take locks that would deadlock with a stat write still open.
pub async fn emit(cx: &ActivityCx<'_>, events: &[ActivityEvent]) {
    for ev in events {
        let scope = Scope::new(Some(ev.guild), ev.slot);
        for (module, sink) in cx.caps.all::<dyn ActivitySink>(scope).await {
            if !sink.wants(ev.kind) {
                continue;
            }
            if let Err(error) = sink.on_activity(cx, ev).await {
                error!(
                    module,
                    %error,
                    guild_id = %ev.guild,
                    user_id = %ev.user,
                    key = ev.key,
                    "activity sink failed"
                );
            }
        }
    }
}
