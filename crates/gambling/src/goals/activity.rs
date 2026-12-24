use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use contracts::eligibility::is_eligible;
use contracts::{Activity, ActivityCx, ActivityEvent, ActivitySink, ContractError};
use serenity::all::{ApplicationId, EmojiId, GenericChannelId};
use sqlx::PgConnection;
use tokio::sync::RwLock;
use tracing::{error, warn};
use zayden_app::receipts;
use zayden_core::{Post, RuntimeState, as_i64, queue_post};

use super::{Advance, Draw, GoalsManager, notice};
use crate::GamblingError;
use crate::events::Event;

const CONSUMER: &str = "goals";

/// Sinks get no `Context`, and the coin emoji is only known from the running bot.
static STATE: OnceLock<Arc<RwLock<RuntimeState>>> = OnceLock::new();

pub(crate) fn keep_state(state: Arc<RwLock<RuntimeState>>) {
    let _ = STATE.set(state);
}

async fn coin() -> Option<EmojiId> {
    STATE.get()?.read().await.emojis().emoji("heads").ok()
}

/// Moves daily goals for things members do outside the casino.
pub struct GoalsActivity;

const fn event(ev: &ActivityEvent) -> Option<Event> {
    match ev.kind {
        Activity::AnswerCorrect => Some(Event::Answer(ev.user)),
        Activity::GameWon(_) => Some(Event::Won(ev.user)),
        Activity::Counted => Some(Event::Counted(ev.user)),
        Activity::VoiceTime { .. }
        | Activity::TicketSolved
        | Activity::SuggestionAccepted => None,
    }
}

async fn has_wallet(
    conn: &mut PgConnection,
    ev: &ActivityEvent,
) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT 1 FROM gambling WHERE slot = $1 AND user_id = $2
        ) AS "exists!""#,
        ev.slot.as_str(),
        as_i64(ev.user.get())
    )
    .fetch_one(conn)
    .await
}

/// `None` when the event changed no goal or was already counted.
async fn advance(
    cx: &ActivityCx<'_>,
    ev: &ActivityEvent,
    event: &Event,
) -> Result<Option<Advance>, GamblingError> {
    let mut tx = cx.app.db.begin().await?;
    if !has_wallet(&mut tx, ev).await? {
        return Ok(None);
    }

    let draw =
        Draw::load(&mut tx, cx.caps, ev.slot, Some(ev.guild), ev.user).await?;
    let pending =
        GoalsManager::prepare(&mut tx, ev.slot, ev.user, event, &draw).await?;
    if pending.is_empty() {
        // A set drawn just now stays; otherwise every event would draw again until
        // one suits it.
        if pending.drawn {
            tx.commit().await?;
        }
        return Ok(None);
    }

    let user = as_i64(ev.user.get());
    if !receipts::claim(&mut tx, CONSUMER, ev.slot, user, &ev.key).await? {
        return Ok(None);
    }
    let advance = pending.settle(&mut tx, ev.slot, ev.user).await?;
    tx.commit().await?;
    Ok(Some(advance))
}

/// The reward is already paid, so a failure is only logged.
async fn announce(
    cx: &ActivityCx<'_>,
    ev: &ActivityEvent,
    channel: GenericChannelId,
    advance: &Advance,
) {
    if advance.completed.is_empty() {
        return;
    }
    let guild = as_i64(ev.guild.get());
    let bot = match cx.app.serving.resolve(guild, ev.slot).await {
        Ok(Some(bot)) => ApplicationId::new(bot.application_id),
        Ok(None) => {
            warn!(guild_id = %ev.guild, "no bot to announce a completed goal");
            return;
        },
        Err(error) => {
            error!(?error, guild_id = %ev.guild, "can't announce a completed goal");
            return;
        },
    };
    let embeds = match notice::embeds(advance, coin().await) {
        Ok(embeds) => embeds,
        Err(error) => {
            error!(?error, "can't write the message for a completed goal");
            return;
        },
    };
    for embed in embeds {
        let post = Post::default().embed(embed);
        let queued =
            queue_post(&cx.app.db, bot, channel.expect_channel(), None, &post).await;
        if let Err(error) = queued {
            error!(%error, channel_id = %channel, "can't queue a completed goal");
        }
    }
}

#[async_trait]
impl ActivitySink for GoalsActivity {
    fn wants(&self, kind: Activity) -> bool {
        matches!(
            kind,
            Activity::AnswerCorrect | Activity::GameWon(_) | Activity::Counted
        )
    }

    async fn on_activity(
        &self,
        cx: &ActivityCx<'_>,
        ev: &ActivityEvent,
    ) -> Result<(), ContractError> {
        let Some(event) = event(ev) else {
            return Ok(());
        };
        if !is_eligible(ev.user, ev.at) {
            return Ok(());
        }

        let Some(advance) = advance(cx, ev, &event).await? else {
            return Ok(());
        };
        if ev.announce
            && let Some(channel) = ev.channel
        {
            announce(cx, ev, channel, &advance).await;
        }
        Ok(())
    }
}
