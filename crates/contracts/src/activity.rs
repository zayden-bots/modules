use async_trait::async_trait;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serenity::all::{GenericChannelId, GuildId, Http, UserId};
use sqlx::PgConnection;
use tracing::error;
use zayden_app::applications::Slot;
use zayden_app::state::AppState;
use zayden_app::tasks::{NewTask, ScheduledTasks};
use zayden_core::{Capabilities, Scope, as_i64};

use crate::ContractError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Game {
    Arcade,
    Jellyfin,
    Chess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

    /// Can be called again with the same key, so it claims a receipt with its
    /// effect.
    async fn on_activity(
        &self,
        cx: &ActivityCx<'_>,
        ev: &ActivityEvent,
    ) -> Result<(), ContractError>;
}

/// Kind of the scheduled task that carries one event to the sinks.
pub const TASK: &str = "activity";

/// Lets the message that shows a result go out before anything a sink announces.
const DELAY: SignedDuration = SignedDuration::from_secs(5);

/// Queues events for the sinks in the caller's transaction, so an event exists
/// exactly when what caused it does.
pub async fn enqueue(
    conn: &mut PgConnection,
    events: &[ActivityEvent],
) -> Result<(), ContractError> {
    let run_at = Timestamp::now() + DELAY;
    for same in events.chunk_by(|a, b| (a.guild, a.slot) == (b.guild, b.slot)) {
        let Some(first) = same.first() else {
            continue;
        };
        let tasks = same
            .iter()
            .map(|ev| {
                Ok(NewTask {
                    kind: TASK,
                    key: format!("activity:{}:{}:{}", ev.guild, ev.user, ev.key),
                    run_at,
                    payload: serde_json::to_value(ev)
                        .map_err(|e| ContractError::Other(Box::new(e)))?,
                })
            })
            .collect::<Result<Vec<_>, ContractError>>()?;
        let guild = as_i64(first.guild.get());
        ScheduledTasks::ensure_for_guild(conn, guild, first.slot, &tasks).await?;
    }
    Ok(())
}

/// Tells every enabled sink. After an error the event has to be delivered again;
/// sinks that already handled it know its key.
pub async fn deliver(
    cx: &ActivityCx<'_>,
    ev: &ActivityEvent,
) -> Result<(), ContractError> {
    let scope = Scope::new(Some(ev.guild), ev.slot);
    let gate = cx.caps.gate(scope).await.ok_or(ContractError::NoSwitches)?;

    let mut outcome = Ok(());
    for (module, sink) in cx.caps.offered::<dyn ActivitySink>() {
        if !gate.allows(module) || !sink.wants(ev.kind) {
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
            outcome = Err(error);
        }
    }
    outcome
}
