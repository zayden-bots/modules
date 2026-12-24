use std::sync::Arc;
use std::time::Duration;

use contracts::{
    Activity,
    ActivityCx,
    ActivityEvent,
    Bump,
    ContractError,
    StatDef,
    activity,
    stats,
};
use jiff::Timestamp;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use tracing::error;
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_app::presence::VoiceMinutes;
use zayden_core::{Capabilities, Identity, Scope, StartCtx, as_i64, as_u64};

pub(crate) const VOICE: StatDef = StatDef::counter("levels.voice");

const TICK: Duration = Duration::from_mins(10);

pub(crate) fn spawn(cx: &StartCtx<'_>) {
    let http = Arc::clone(&cx.ctx.http);
    let app = Arc::clone(&cx.app);
    let caps = Arc::clone(&cx.caps);
    let me = cx.me;
    tokio::spawn(async move {
        let cx = ActivityCx { http: &http, app: &app, caps: &caps };
        loop {
            tokio::time::sleep(TICK).await;
            collect(&cx, me, Timestamp::now()).await;
        }
    });
}

/// Saves the voice minutes earned since the last call and pays for them.
pub async fn collect(cx: &ActivityCx<'_>, me: Identity, now: Timestamp) {
    let slot = me.slot;
    let minutes = cx.app.presence.take_minutes(now);
    for minutes in minutes.chunk_by(|a, b| a.guild == b.guild) {
        let Some(first) = minutes.first() else {
            continue;
        };
        let guild = GuildId::new(as_u64(first.guild));
        let Some(gate) = cx.caps.gate(Scope::new(Some(guild), slot)).await else {
            cx.app.presence.put_back(minutes);
            continue;
        };
        if !gate.allows("levels") {
            continue;
        }
        // Two bots of one slot can share a server; both see the same people talk.
        match cx.app.serving.resolve(first.guild, slot).await {
            Ok(Some(bot))
                if bot.present && bot.application_id != me.application_id.get() =>
            {
                continue;
            },
            Ok(_) => {},
            Err(error) => {
                error!(guild_id = %guild, %error, "failed to find the serving bot; retrying next time");
                cx.app.presence.put_back(minutes);
                continue;
            },
        }
        if let Err(error) = record(&cx.app.db, cx.caps, slot, guild, minutes).await {
            error!(guild_id = %guild, %error, "failed to save voice minutes; retrying next time");
            cx.app.presence.put_back(minutes);
            continue;
        }
        activity::emit(cx, &events(slot, guild, minutes, now)).await;
    }
}

/// Adds one guild's minutes to the ledger: all of them, or none on an error.
pub async fn record(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    guild: GuildId,
    minutes: &[VoiceMinutes],
) -> Result<(), ContractError> {
    let bumps: Vec<_> = minutes
        .iter()
        .map(|entry| Bump { user: entry.user, stat: VOICE, amount: entry.minutes })
        .collect();

    let mut tx = pool.begin().await?;
    ensure_guild(&mut *tx, as_i64(guild.get())).await?;
    stats::record(&mut tx, caps, slot, Some(guild), &bumps).await?;
    tx.commit().await?;
    Ok(())
}

fn events(
    slot: Slot,
    guild: GuildId,
    minutes: &[VoiceMinutes],
    now: Timestamp,
) -> Vec<ActivityEvent> {
    minutes
        .iter()
        .map(|entry| ActivityEvent {
            guild,
            slot,
            user: UserId::new(as_u64(entry.user)),
            at: now,
            key: format!("voice:{}", now.as_second()),
            channel: None,
            announce: false,
            kind: Activity::VoiceTime {
                minutes: u16::try_from(entry.minutes).unwrap_or(u16::MAX),
            },
        })
        .collect()
}
