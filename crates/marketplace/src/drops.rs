use jiff::SignedDuration;
use serenity::all::{CreateMessage, Http};
use zayden_app::restrictions::{self, Action};
use zayden_app::state::AppState;
use zayden_core::text::truncate;
use zayden_core::{HandlerError, after_now, escape_markdown};

use crate::access::is_on;
use crate::forum::{dm, user_id};
use crate::log::thread_link;
use crate::price::is_lower;
use crate::store::{self, Behind, Listing, Status};
use crate::tasks::{PostPayload, queue_price};

/// Many messages at once would hold up the other tasks of the bot.
const BATCH: usize = 10;
const MORE: SignedDuration = SignedDuration::from_secs(10);
const MAX_QUOTE: usize = 700;

pub async fn run(
    http: &Http,
    app: &AppState,
    payload: PostPayload,
) -> Result<(), HandlerError> {
    let listing = store::get(&app.db, payload.listing)
        .await?
        .filter(|listing| listing.status == Status::Open);
    let Some(listing) = listing else {
        return Ok(());
    };
    if !is_on(app, listing.guild, listing.slot).await {
        return Ok(());
    }

    let mut members = store::behind(&app.db, listing.id).await?;
    members.retain(|member| is_lower(&listing.price, &member.price));
    let users: Vec<i64> = members.iter().map(|member| member.user).collect();
    let blocked =
        restrictions::among(&app.db, listing.guild, &users, Action::Trade).await?;
    members.retain(|member| !blocked.contains(&member.user));
    if members.is_empty() {
        return Ok(());
    }

    store::told(&app.db, listing.id).await?;
    for member in members.iter().take(BATCH) {
        // Saved first: a missing message is better than the same one twice.
        if store::heard(&app.db, listing.id, member, &listing.price).await? {
            let message = CreateMessage::new().content(notice(&listing, member));
            dm(http, &app.db, user_id(member.user), message).await;
        }
    }
    if members.len() > BATCH {
        let mut conn = app.db.acquire().await?;
        queue_price(&mut conn, &listing, after_now(MORE)).await?;
    }
    Ok(())
}

#[must_use]
pub fn notice(listing: &Listing, member: &Behind) -> String {
    let quote = |text: &str| truncate(&escape_markdown(text), MAX_QUOTE, "…");
    let link = listing.thread.map_or_default(|thread| {
        format!("\n{}", thread_link(listing.guild, thread))
    });
    format!(
        "New price for **{}**. You pressed **I'm interested** on this post.\n**Before**\n{}\n**Now**\n{}{link}\n-# `/me privacy` turns these messages off.",
        escape_markdown(&listing.item),
        quote(&member.price),
        quote(&listing.price)
    )
}
