use std::collections::BTreeSet;
use std::time::Duration;

use serenity::all::{
    ButtonStyle,
    CreateAllowedMentions,
    CreateMessage,
    EditMessage,
    EditThread,
    GuildThread,
    Http,
    MessageId,
    Nonce,
};
use serenity::small_fixed_array::FixedString;
use tokio::time::timeout;
use tracing::{debug, error, warn};
use zayden_app::config::MarketSettingsRow;
use zayden_app::state::AppState;
use zayden_app::tasks::Task;
use zayden_core::{
    HandlerError,
    Identity,
    TaskCtx,
    button,
    button_row,
    escape_markdown,
    is_transient,
};

use crate::fields::Kind;
use crate::forum::{self, is_gone, thread_id, user_id};
use crate::log::{self, thread_link};
use crate::state::MarketState;
use crate::store::{self, CloseReason, Listing, Status, Trade, TradeStatus};
use crate::tasks::{ASK, AskPayload, RENAME_LIMIT, SYNC, SyncPayload, retry_sync};
use crate::{history, ids, render};

/// Serenity waits out a limit on its own, and until then no other task of the bot
/// would run.
const RENAME_TIMEOUT: Duration = Duration::from_secs(10);
/// A refused rename may also hold up what else is sent to the thread.
const SYNC_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) async fn run(
    state: &MarketState,
    cx: &TaskCtx<'_>,
    task: &Task,
) -> Result<(), HandlerError> {
    match task.kind.as_str() {
        SYNC => {
            let payload: SyncPayload = task.payload().map_err(HandlerError::new)?;
            sync(state, cx, payload).await
        },
        ASK => {
            let payload: AskPayload = task.payload().map_err(HandlerError::new)?;
            ask(&cx.ctx.http, &cx.app, task.id, payload).await
        },
        _ => Ok(()),
    }
}

async fn sync(
    state: &MarketState,
    cx: &TaskCtx<'_>,
    payload: SyncPayload,
) -> Result<(), HandlerError> {
    let (http, app) = (&cx.ctx.http, &cx.app);
    let SyncPayload { listing: id, attempt } = payload;
    let Some(listing) = store::get(&app.db, id).await? else {
        return Ok(());
    };
    let updated =
        timeout(SYNC_TIMEOUT, update(state, http, app, cx.me, &listing)).await;
    let delay = match updated {
        Ok(Ok(true)) => return Ok(()),
        Ok(Ok(false)) => Some(RENAME_LIMIT),
        Ok(Err(error)) => {
            warn!(?error, listing = id, attempt, "market post not synced");
            None
        },
        Err(_) => {
            warn!(listing = id, attempt, "sync of a market post timed out");
            Some(RENAME_LIMIT)
        },
    };
    let mut conn = app.db.acquire().await?;
    if !retry_sync(&mut conn, &listing, attempt, delay).await? {
        error!(listing = id, "gave up on syncing a market post");
    }
    Ok(())
}

async fn update(
    state: &MarketState,
    http: &Http,
    app: &AppState,
    me: Identity,
    listing: &Listing,
) -> Result<bool, HandlerError> {
    let Some(thread) = listing.thread.map(thread_id) else {
        return Ok(true);
    };
    // Not from the cache, which can lag behind the last sync.
    let thread = match http.get_channel(thread.widen()).await {
        Ok(channel) => channel.thread(),
        Err(error) if is_gone(&error) => {
            lost(app, listing).await?;
            return Ok(true);
        },
        Err(error) => return Err(error.into()),
    };
    let Some(thread) = thread else {
        return Ok(true);
    };

    let settings = app.settings.market.get(listing.guild).await?;
    retag(http, &settings, listing, &thread).await?;
    if listing.application == me.application_i64() {
        edit_first(http, app, listing, &thread).await?;
    }
    let renamed = rename(state, http, listing, &thread).await?;
    // Nobody could answer in a locked post.
    if listing.status == Status::Closed
        && !store::has_waiting(&app.db, listing.id).await?
    {
        let ended = EditThread::new().locked(true).archived(true);
        thread.id.edit(http, ended).await?;
    }
    // A closed post isn't opened again for its title.
    Ok(renamed || listing.status == Status::Closed)
}

async fn lost(app: &AppState, listing: &Listing) -> Result<(), HandlerError> {
    let mut tx = app.db.begin().await?;
    let reason = CloseReason::Deleted;
    if let Some(listing) = store::close(&mut tx, listing.id, reason).await? {
        log::closed(&mut tx, &listing, reason).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn retag(
    http: &Http,
    settings: &MarketSettingsRow,
    listing: &Listing,
    thread: &GuildThread,
) -> Result<(), HandlerError> {
    let tags = forum::tags(http, thread.parent_id, listing, settings).await?;

    let mut edit =
        thread.thread_metadata.archived().then(|| EditThread::new().archived(false));
    let now: BTreeSet<_> = thread.applied_tags.iter().copied().collect();
    if !tags.is_empty() && now != tags.iter().copied().collect() {
        edit = Some(edit.unwrap_or_default().applied_tags(tags));
    }
    if let Some(edit) = edit {
        thread.id.edit(http, edit).await?;
    }
    Ok(())
}

async fn rename(
    state: &MarketState,
    http: &Http,
    listing: &Listing,
    thread: &GuildThread,
) -> Result<bool, HandlerError> {
    let title = render::title(listing.kind, listing.country, &listing.item);
    if thread.base.name.as_str() == title {
        return Ok(true);
    }
    let Some(lease) = state.begin_rename(listing.id) else {
        return Ok(false);
    };
    let edit = thread.id.edit(http, EditThread::new().name(title));
    match timeout(RENAME_TIMEOUT, edit).await {
        Ok(renamed) => {
            state.end_rename(listing.id, lease);
            renamed?;
            Ok(true)
        },
        Err(_) => Ok(false),
    }
}

async fn edit_first(
    http: &Http,
    app: &AppState,
    listing: &Listing,
    thread: &GuildThread,
) -> Result<(), HandlerError> {
    let owner = forum::owner(http, listing).await?;
    let trades = history::load(&app.db, listing.member()).await?;
    let history = history::line(&trades, owner.joined);
    // Without content or files, so the link and the video stay.
    let edit = EditMessage::new()
        .embed(render::embed(listing, &owner.name, &history))
        .components(render::buttons(listing.status));
    // In a forum the first message has the id of its thread.
    let first = MessageId::new(thread.id.get());
    match thread.id.widen().edit_message(http, first, edit).await {
        Ok(_) => Ok(()),
        Err(error) if is_gone(&error) => {
            debug!(listing = listing.id, "first message of a market post is gone");
            Ok(())
        },
        Err(error) => Err(error.into()),
    }
}

#[must_use]
pub fn question(listing: &Listing, trade: &Trade) -> String {
    let item = escape_markdown(&listing.item);
    let owner = user_id(trade.owner);
    let claim = match trade.kind {
        Kind::Sell => format!(
            "<@{owner}> says they sold you **{item}**. Press Confirm only after it has arrived."
        ),
        Kind::Trade => format!(
            "<@{owner}> says they traded **{item}** with you. Press Confirm only after your side has arrived."
        ),
        Kind::Buy => format!(
            "<@{owner}> says they bought **{item}** from you. Press Confirm if that is right."
        ),
    };
    let until = trade.confirm_by.as_second();
    format!("{claim}\nWithout an answer by <t:{until}:D> it doesn't count.")
}

#[must_use]
pub fn answer_buttons(trade: i64) -> Vec<serenity::all::CreateButton<'static>> {
    vec![
        button(format!("{}{trade}", ids::CONFIRM), "Confirm", ButtonStyle::Success),
        button(format!("{}{trade}", ids::NOT_ME), "Not me", ButtonStyle::Secondary),
    ]
}

async fn ask(
    http: &Http,
    app: &AppState,
    task: i64,
    payload: AskPayload,
) -> Result<(), HandlerError> {
    let Some(trade) = store::trade(&app.db, payload.trade).await? else {
        return Ok(());
    };
    if trade.status != TradeStatus::Waiting {
        return Ok(());
    }
    let Some(listing) = store::get(&app.db, trade.listing).await? else {
        return Ok(());
    };

    let partner = user_id(trade.partner);
    let question = question(&listing, &trade);
    let reminder = if payload.reminder { "Reminder: " } else { "" };
    let buttons = || vec![button_row(answer_buttons(trade.id))];

    if let Some(thread) = listing.thread {
        let message = CreateMessage::new()
            .content(format!("<@{partner}> {reminder}{question}"))
            .components(buttons())
            .allowed_mentions(CreateAllowedMentions::new().users(vec![partner]))
            // Another try after a lost answer doesn't ask twice.
            .nonce(Nonce::String(FixedString::from_string_trunc(task.to_string())))
            .enforce_nonce(true);
        match thread_id(thread).widen().send_message(http, message).await {
            Ok(_) => {},
            Err(error) if is_transient(&error) => return Err(error.into()),
            Err(error) => {
                warn!(?error, trade = trade.id, "trade not asked about in its post");
            },
        }
    }

    // An error means nobody is messaged, rather than someone who opted out.
    match contracts::privacy::is_allowed(
        &app.db,
        &contracts::privacy::DIRECT_MESSAGES,
        partner,
    )
    .await
    {
        Ok(true) => {},
        Ok(false) => return Ok(()),
        Err(error) => {
            warn!(?error, trade = trade.id, "privacy choice not read, no DM sent");
            return Ok(());
        },
    }
    let place = listing.thread.map_or_default(|thread| {
        format!("\n{}", thread_link(listing.guild, thread))
    });
    let message = CreateMessage::new()
        .content(format!("{reminder}{question}{place}"))
        .components(buttons());
    if let Err(error) = partner.dm(http, message).await {
        debug!(?error, trade = trade.id, "trade not asked about in a DM");
    }
    Ok(())
}
