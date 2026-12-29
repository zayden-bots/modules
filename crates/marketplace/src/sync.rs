use std::collections::BTreeSet;
use std::time::Duration;

use serenity::all::{
    ButtonStyle,
    CreateAllowedMentions,
    CreateButton,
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
use crate::forum::{self, dm, is_gone, thread_id, user_id};
use crate::log::thread_link;
use crate::state::MarketState;
use crate::store::{self, CloseReason, Listing, Side, Status, Trade, TradeStatus};
use crate::tasks::{
    ASK,
    AskPayload,
    PRICE,
    PostPayload,
    RENAME_LIMIT,
    RENEW,
    SYNC,
    SyncPayload,
    retry_sync,
};
use crate::{close, drops, history, ids, render, renewal, tags};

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
        RENEW => {
            let payload: PostPayload = task.payload().map_err(HandlerError::new)?;
            renewal::run(state, &cx.ctx.http, &cx.app, payload).await
        },
        PRICE => {
            let payload: PostPayload = task.payload().map_err(HandlerError::new)?;
            drops::run(&cx.ctx.http, &cx.app, payload).await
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
            close::one(&app.db, listing.id, CloseReason::Deleted).await?;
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

async fn retag(
    http: &Http,
    settings: &MarketSettingsRow,
    listing: &Listing,
    thread: &GuildThread,
) -> Result<(), HandlerError> {
    let now = &thread.applied_tags;
    let tags =
        tags::read(http, thread.parent_id, listing, &settings.tags, now).await?;
    // With those the owner and staff picked.
    let tags = tags::ids_of(&tags.kept());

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
        .components(render::buttons(listing));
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
    let who = user_id(trade.claimant());
    let claim = match (trade.named_by, trade.kind) {
        (Side::Owner, Kind::Sell) => format!(
            "<@{who}> says they sold you **{item}**. Press Confirm only after it has arrived."
        ),
        (Side::Owner, Kind::Trade) => format!(
            "<@{who}> says they traded **{item}** with you. Press Confirm only after your side has arrived."
        ),
        (Side::Owner, Kind::Buy) => format!(
            "<@{who}> says they bought **{item}** from you. Press Confirm if that is right."
        ),
        (Side::Partner, Kind::Sell) => {
            format!("<@{who}> says they bought **{item}** from you. Is that right?")
        },
        (Side::Partner, Kind::Trade) => format!(
            "<@{who}> says they traded with you for **{item}**. Press Yes only after your side has arrived."
        ),
        (Side::Partner, Kind::Buy) => format!(
            "<@{who}> says they sold you **{item}**. Press Yes only after it has arrived."
        ),
    };
    let until = trade.confirm_by.as_second();
    format!("{claim}\nWithout an answer by <t:{until}:D> it doesn't count.")
}

#[must_use]
pub fn answer_buttons(trade: &Trade) -> Vec<CreateButton<'static>> {
    let confirm = format!("{}{}", ids::CONFIRM, trade.id);
    let not_me = format!("{}{}", ids::NOT_ME, trade.id);
    match trade.named_by {
        Side::Owner => vec![
            button(confirm, "Confirm", ButtonStyle::Success),
            button(not_me, "Not me", ButtonStyle::Secondary),
        ],
        // The one who named it can't know whether anything is left.
        Side::Partner => vec![
            button(
                format!("{confirm}{}", ids::ALL),
                "Yes, that was everything",
                ButtonStyle::Success,
            ),
            button(confirm, "Yes, there is more", ButtonStyle::Primary),
            button(not_me, "No", ButtonStyle::Secondary),
        ],
    }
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

    let asked = user_id(trade.asked());
    let question = question(&listing, &trade);
    let reminder = if payload.reminder { "Reminder: " } else { "" };
    let buttons = || vec![button_row(answer_buttons(&trade))];

    if let Some(thread) = listing.thread {
        let message = CreateMessage::new()
            .content(format!("<@{asked}> {reminder}{question}"))
            .components(buttons())
            .allowed_mentions(CreateAllowedMentions::new().users(vec![asked]))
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

    let place = listing.thread.map_or_default(|thread| {
        format!("\n{}", thread_link(listing.guild, thread))
    });
    let message = CreateMessage::new()
        .content(format!("{reminder}{question}{place}"))
        .components(buttons());
    dm(http, &app.db, asked, message).await;
    Ok(())
}
