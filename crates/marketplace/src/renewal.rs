use std::time::Duration;

use jiff::Timestamp;
use serenity::all::{
    ButtonStyle,
    CreateAllowedMentions,
    CreateButton,
    CreateMessage,
    EditThread,
    GuildId,
    Http,
    Nonce,
};
use serenity::small_fixed_array::FixedString;
use tokio::time::timeout;
use tracing::warn;
use zayden_app::state::AppState;
use zayden_core::{
    HandlerError,
    as_u64,
    button,
    button_row,
    escape_markdown,
    is_transient,
};

use crate::bot::Bot;
use crate::fields::Kind;
use crate::forum::{dm, is_gone, thread_id, user_id};
use crate::log::{self, thread_link};
use crate::state::MarketState;
use crate::store::{self, CloseReason, Listing, Renewal};
use crate::tasks::PostPayload;
use crate::{catch_up, close, ids};

/// Serenity waits out a limit on its own, and until then no other task of the bot
/// would run.
const TIMEOUT: Duration = Duration::from_secs(30);

pub async fn run(
    state: &MarketState,
    http: &Http,
    app: &AppState,
    payload: PostPayload,
) -> Result<(), HandlerError> {
    let Some(listing) = store::get(&app.db, payload.listing).await? else {
        return Ok(());
    };
    // Until then what the owner wrote while the bot was away isn't counted.
    if !state.is_caught_up(listing.guild) {
        return Ok(());
    }
    match store::renewal(&app.db, listing.id).await? {
        Renewal::NotDue => Ok(()),
        Renewal::Ask(until) => {
            let asked = ask(http, app, &listing, until);
            if let Ok(asked) = timeout(TIMEOUT, asked).await {
                return asked;
            }
            warn!(listing = listing.id, "owner of a market post not asked in time");
            Ok(())
        },
        Renewal::Expire => {
            let read = look_again(state, http, app, &listing);
            if let Ok(read) = timeout(TIMEOUT, read).await {
                read?;
                return expire(app, &listing).await;
            }
            warn!(listing = listing.id, "market post not read in time");
            Ok(())
        },
    }
}

#[must_use]
pub fn question(listing: &Listing, until: Timestamp) -> String {
    let item = escape_markdown(&listing.item);
    let asks = match listing.kind {
        Kind::Sell | Kind::Trade => format!("Is **{item}** still available?"),
        Kind::Buy => format!("Are you still looking for **{item}**?"),
    };
    let until = until.as_second();
    format!(
        "{asks} Press Renew or write something in the post. Without a sign from you I close it <t:{until}:R>."
    )
}

pub fn renew_button(listing: i64) -> CreateButton<'static> {
    button(format!("{}{listing}", ids::RENEW), "Renew", ButtonStyle::Success)
}

async fn ask(
    http: &Http,
    app: &AppState,
    listing: &Listing,
    until: Timestamp,
) -> Result<(), HandlerError> {
    let Some(thread) = listing.thread else {
        return Ok(());
    };
    let owner = user_id(listing.owner);
    let question = question(listing, until);
    let row = || vec![button_row(vec![renew_button(listing.id)])];

    // Buttons don't work in an archived post, and a quiet one is archived.
    let channel = thread_id(thread);
    match channel.edit(http, EditThread::new().archived(false)).await {
        Ok(_) => {},
        Err(error) if is_gone(&error) => {
            close::one(&app.db, listing.id, CloseReason::Deleted).await?;
            return Ok(());
        },
        Err(error) if is_transient(&error) => return Err(error.into()),
        Err(error) => {
            warn!(?error, listing = listing.id, "market post not reopened");
        },
    }
    let message = CreateMessage::new()
        .content(format!("<@{owner}> {question}"))
        .components(row())
        .allowed_mentions(CreateAllowedMentions::new().users(vec![owner]))
        // By post, because another try is a new task.
        .nonce(Nonce::String(FixedString::from_string_trunc(format!(
            "renew{}",
            listing.id
        ))))
        .enforce_nonce(true);
    match channel.widen().send_message(http, message).await {
        Ok(_) => {},
        Err(error) if is_transient(&error) => return Err(error.into()),
        // The post ends all the same, or it would stay up for good.
        Err(error) => {
            warn!(?error, listing = listing.id, "owner not asked in the post");
        },
    }

    if store::asked(&app.db, listing.id, until).await? {
        let link = thread_link(listing.guild, thread);
        let message = CreateMessage::new()
            .content(format!("{question}\n{link}"))
            .components(row());
        dm(http, &app.db, owner, message).await;
    }
    Ok(())
}

async fn look_again(
    state: &MarketState,
    http: &Http,
    app: &AppState,
    listing: &Listing,
) -> Result<(), HandlerError> {
    let bot = Bot { http, app, slot: listing.slot };
    let guild = GuildId::new(as_u64(listing.guild));
    let posts = store::reachable(&app.db, listing.guild, listing.slot).await?;
    if let Some(post) = posts.iter().find(|post| post.listing == listing.id) {
        catch_up::follow(state, bot, guild, None, post, true).await?;
    }
    Ok(())
}

async fn expire(app: &AppState, listing: &Listing) -> Result<(), HandlerError> {
    let mut tx = app.db.begin().await?;
    if let Some(closed) = store::expire(&mut tx, listing.id).await? {
        log::closed(&mut tx, &closed, CloseReason::Expired).await?;
    }
    tx.commit().await?;
    Ok(())
}
