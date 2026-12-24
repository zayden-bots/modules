use std::sync::Arc;

use contracts::HostCatalog;
use jiff::Timestamp;
use jiff::civil::Date;
use serenity::all::{
    ChannelId,
    Context,
    CreateAllowedMentions,
    CreateAttachment,
    CreateEmbed,
    CreateMessage,
    GuildId,
};
use serenity::http::Http;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::state::AppState;
use zayden_core::{CronJob, CronResult, Identity, Scope, as_u64};

use crate::chess::{self, PNG_NAME};
use crate::freegames::{self, Store};
use crate::settings::{self, DiscoverSettings};
use crate::state::DiscoverState;

const CHESS_ID: &str = "discover_chess";
const CHESS_SCHEDULE: &str = "0 0 * * * * *";
const FREEGAMES_ID: &str = "discover_freegames";
const FREEGAMES_SCHEDULE: &str = "0 30 * * * * *";

pub(crate) fn chess_job(state: Arc<DiscoverState>, me: Identity) -> CronResult {
    let application = me.application_i64();
    CronJob::new(CHESS_ID, CHESS_SCHEDULE).map(|job| {
        job.set_action(move |ctx: Context, pool: PgPool| {
            let state = Arc::clone(&state);
            async move {
                chess_tick(&state, &ctx.http, &pool, application, Timestamp::now())
                    .await;
            }
        })
    })
}

pub(crate) fn freegames_job(state: Arc<DiscoverState>, me: Identity) -> CronResult {
    CronJob::new(FREEGAMES_ID, FREEGAMES_SCHEDULE).map(|job| {
        job.set_action(move |ctx: Context, pool: PgPool| {
            let state = Arc::clone(&state);
            async move {
                freegames_tick(&state, &ctx.http, &pool, me).await;
            }
        })
    })
}

async fn enabled(app: &AppState, guild: i64) -> bool {
    // Discover runs only in the Zayden binary.
    match app.modules.states(guild, Slot::Zayden).await {
        Ok(states) => states.get("discover") != Some(&false),
        Err(error) => {
            tracing::warn!(
                ?error,
                guild_id = guild,
                "discover module state lookup failed"
            );
            false
        },
    }
}

async fn chess_tick(
    state: &DiscoverState,
    http: &Http,
    pool: &PgPool,
    application: i64,
    now: Timestamp,
) {
    let Some(app) = state.app() else {
        tracing::debug!("discover chess tick before start");
        return;
    };
    let rows = match settings::list_chess(pool, application).await {
        Ok(rows) => rows,
        Err(error) => {
            tracing::error!(?error, "discover chess row query failed");
            return;
        },
    };
    let mut due = Vec::new();
    for row in rows.iter().filter(|row| chess::is_due(row, now)) {
        if enabled(app, row.guild_id).await {
            due.push(row);
        }
    }
    if due.is_empty() {
        return;
    }

    let puzzle = match state.daily_puzzle(&app.http, now).await {
        Ok(puzzle) => puzzle,
        Err(error) => {
            tracing::warn!(?error, "discover chess puzzle fetch failed");
            return;
        },
    };
    let png = match state.chess_png(&puzzle).await {
        Ok(png) => png,
        Err(error) => {
            tracing::warn!(?error, "discover chess render failed");
            return;
        },
    };

    let today = chess::today(now);
    for row in due {
        post_chess(http, pool, row, today, &puzzle, &png).await;
    }
}

async fn post_chess(
    http: &Http,
    pool: &PgPool,
    row: &DiscoverSettings,
    today: Date,
    puzzle: &chess::DailyPuzzle,
    png: &[u8],
) {
    let guild = row.guild_id;
    match settings::claim_chess(pool, guild, today).await {
        Ok(true) => {},
        Ok(false) => return,
        Err(error) => {
            tracing::error!(?error, guild_id = guild, "discover chess claim failed");
            return;
        },
    }
    let Some(channel) = row.chess_channel_id else {
        return;
    };
    let message = CreateMessage::new()
        .embed(chess::embed(puzzle))
        .add_file(CreateAttachment::bytes(png.to_vec(), PNG_NAME))
        .components(chess::components(puzzle))
        .allowed_mentions(CreateAllowedMentions::new());
    if let Err(error) =
        ChannelId::new(as_u64(channel)).widen().send_message(http, message).await
    {
        tracing::warn!(?error, guild_id = guild, "discover chess post failed");
        if let Err(error) =
            settings::release_chess(pool, guild, today, row.chess_last_posted).await
        {
            tracing::error!(
                ?error,
                guild_id = guild,
                "discover chess release failed"
            );
        }
    }
}

/// `None` when the bot has just started, hosting is off here, or it isn't set up.
async fn host_catalog(
    state: &DiscoverState,
    guild: i64,
    slot: Slot,
) -> Option<Arc<dyn HostCatalog>> {
    let scope = Scope::new(Some(GuildId::new(as_u64(guild))), slot);
    state.caps()?.get::<dyn HostCatalog>(scope).await
}

async fn freegames_tick(
    state: &DiscoverState,
    http: &Http,
    pool: &PgPool,
    me: Identity,
) {
    let Some(app) = state.app() else {
        tracing::debug!("discover free-games tick before start");
        return;
    };
    let rows = match settings::list_freegames(pool, me.application_i64()).await {
        Ok(rows) => rows,
        Err(error) => {
            tracing::error!(?error, "discover free-games row query failed");
            return;
        },
    };
    if rows.is_empty() {
        return;
    }
    let items = match state.giveaways(&app.http, Store::All).await {
        Ok(items) => items,
        Err(error) => {
            tracing::warn!(?error, "discover free-games fetch failed");
            return;
        },
    };
    for row in &rows {
        if !enabled(app, row.guild_id).await {
            continue;
        }
        let catalog = host_catalog(state, row.guild_id, me.slot).await;
        post_freegames(http, pool, row, &items, catalog.as_deref()).await;
    }
}

async fn post_freegames(
    http: &Http,
    pool: &PgPool,
    row: &DiscoverSettings,
    items: &[freegames::Giveaway],
    catalog: Option<&dyn HostCatalog>,
) {
    let guild = row.guild_id;
    let Some(change) = freegames::detect_change(&row.freegames_seen_ids, items)
    else {
        return;
    };
    match settings::claim_freegames(
        pool,
        guild,
        &row.freegames_seen_ids,
        &change.next_seen,
    )
    .await
    {
        Ok(true) => {},
        Ok(false) => return,
        Err(error) => {
            tracing::error!(
                ?error,
                guild_id = guild,
                "discover free-games claim failed"
            );
            return;
        },
    }
    let Some(channel) = row.freegames_channel_id else {
        return;
    };
    let buttons =
        catalog.and_then(|catalog| freegames::host_buttons(&change.new, catalog));
    let message = CreateMessage::new()
        .embed(
            CreateEmbed::new()
                .title("New free games")
                .description(freegames::gamerpower_description(&change.new, None)),
        )
        .components(Vec::from_iter(buttons))
        .allowed_mentions(CreateAllowedMentions::new());
    if let Err(error) =
        ChannelId::new(as_u64(channel)).widen().send_message(http, message).await
    {
        tracing::warn!(?error, guild_id = guild, "discover free-games post failed");
        if let Err(error) = settings::release_freegames(
            pool,
            guild,
            &change.next_seen,
            &row.freegames_seen_ids,
        )
        .await
        {
            tracing::error!(
                ?error,
                guild_id = guild,
                "discover free-games release failed"
            );
        }
    }
}
