use std::sync::Arc;
use std::time::Duration;

use contracts::{
    Activity,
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
use zayden_app::state::AppState;
use zayden_core::{Capabilities, Identity, Scope, StartCtx, as_i64, as_u64};

pub(crate) const VOICE: StatDef = StatDef::counter("levels.voice");

const TICK: Duration = Duration::from_mins(10);

pub(crate) fn spawn(cx: &StartCtx<'_>) {
    let app = Arc::clone(&cx.app);
    let caps = Arc::clone(&cx.caps);
    let me = cx.me;
    tokio::spawn(async move {
        let mut since = Timestamp::now();
        loop {
            tokio::time::sleep(TICK).await;
            let now = Timestamp::now();
            collect(&app, &caps, me, since, now).await;
            since = now;
        }
    });
}

/// Saves the voice minutes earned since the last call, at `since`, and pays for
/// them.
pub async fn collect(
    app: &AppState,
    caps: &Capabilities,
    me: Identity,
    since: Timestamp,
    now: Timestamp,
) {
    let slot = me.slot;
    let minutes = app.presence.take_minutes(now);
    for minutes in minutes.chunk_by(|a, b| a.guild == b.guild) {
        let Some(first) = minutes.first() else {
            continue;
        };
        let guild = GuildId::new(as_u64(first.guild));
        let Some(gate) = caps.gate(Scope::new(Some(guild), slot)).await else {
            app.presence.put_back(minutes);
            continue;
        };
        if !gate.allows("levels") {
            continue;
        }
        // Two bots of one slot can share a server; both see the same people talk.
        match app.serving.resolve(first.guild, slot).await {
            Ok(Some(bot))
                if bot.present && bot.application_id != me.application_id.get() =>
            {
                continue;
            },
            Ok(_) => {},
            Err(error) => {
                error!(guild_id = %guild, %error, "failed to find the serving bot; retrying next time");
                app.presence.put_back(minutes);
                continue;
            },
        }
        // When the serving bot changes, both have minutes from around the change.
        // The first to save them is the only one paid.
        match saved_since(&app.db, slot, guild, since).await {
            Ok(false) => {},
            Ok(true) => continue,
            Err(error) => {
                error!(guild_id = %guild, %error, "failed to look for saved voice minutes; retrying next time");
                app.presence.put_back(minutes);
                continue;
            },
        }
        if let Err(error) = record(&app.db, caps, slot, guild, minutes, now).await {
            error!(guild_id = %guild, %error, "failed to save voice minutes; retrying next time");
            app.presence.put_back(minutes);
        }
    }
}

/// Receipts have no guild, so the key names it.
fn batch_key(guild: GuildId, saved: i64) -> String {
    format!("voice:{guild}:{saved}")
}

fn saved_at(key: &str) -> Option<i64> {
    key.rsplit_once(':')?.1.parse().ok()
}

/// Whether another bot saved this guild's minutes after `since`; this bot's own
/// batches are never later than that.
async fn saved_since(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    since: Timestamp,
) -> sqlx::Result<bool> {
    let since = since.as_second();
    let keys = sqlx::query_scalar!(
        "SELECT DISTINCT key FROM activity_log
        WHERE guild_id = $1 AND slot = $2 AND stat = $3
            AND at > to_timestamp($4::bigint) - INTERVAL '1 minute'",
        as_i64(guild.get()),
        slot.as_str(),
        VOICE.key,
        since,
    )
    .fetch_all(pool)
    .await?;
    Ok(keys.iter().filter_map(|key| saved_at(key)).any(|at| at > since))
}

/// Adds one guild's minutes to the ledger and queues their events: all of them, or
/// none on an error.
pub async fn record(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    guild: GuildId,
    minutes: &[VoiceMinutes],
    now: Timestamp,
) -> Result<(), ContractError> {
    let key = batch_key(guild, now.as_second());
    let bumps: Vec<_> = minutes
        .iter()
        .map(|entry| Bump { user: entry.user, stat: VOICE, amount: entry.minutes })
        .collect();

    let mut tx = pool.begin().await?;
    ensure_guild(&mut *tx, as_i64(guild.get())).await?;
    activity::enqueue(&mut tx, &events(slot, guild, minutes, now, &key)).await?;
    stats::record(&mut tx, caps, slot, Some(guild), &key, &bumps).await?;
    tx.commit().await?;
    Ok(())
}

fn events(
    slot: Slot,
    guild: GuildId,
    minutes: &[VoiceMinutes],
    now: Timestamp,
    key: &str,
) -> Vec<ActivityEvent> {
    minutes
        .iter()
        .map(|entry| ActivityEvent {
            guild,
            slot,
            user: UserId::new(as_u64(entry.user)),
            at: now,
            key: key.to_owned(),
            channel: None,
            announce: false,
            kind: Activity::VoiceTime {
                minutes: u16::try_from(entry.minutes).unwrap_or(u16::MAX),
            },
        })
        .collect()
}
