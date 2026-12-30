use jiff::{SignedDuration, Timestamp};
use serenity::all::{RoleId, UserId};
use sqlx::PgConnection;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Source;
use zayden_app::reputation::{self, Member};
use zayden_core::mod_log::{Entry, mention};
use zayden_core::text::truncate;
use zayden_core::{as_u64, escape_markdown, mod_log, serenity_to_jiff};

use crate::contact::redact;
use crate::history::{self, TOPICS, TradeHistory};
use crate::media::Print;
use crate::store::{CloseReason, Edited, Listing, Trade};

/// The most that is quoted of one field before and after an edit.
const MAX_CHANGE: usize = 500;
/// The most that is shown of the name of a file, or of a link.
const MAX_NAME: usize = 100;

#[must_use]
pub fn thread_link(guild: i64, thread: i64) -> String {
    format!("https://discord.com/channels/{}/{}", as_u64(guild), as_u64(thread))
}

fn account_age(user: i64, now: Timestamp) -> String {
    let created = serenity_to_jiff(&UserId::new(as_u64(user)).created_at());
    let age = created.map_or(SignedDuration::ZERO, |at| now.duration_since(at));
    format!("account {} days old", age.as_hours() / 24)
}

fn post_link(listing: &Listing) -> String {
    let item = escape_markdown(&listing.item);
    match listing.thread {
        Some(thread) => format!("[{item}]({})", thread_link(listing.guild, thread)),
        None => item,
    }
}

pub trait MarketEntry {
    #[must_use]
    fn listing(self, listing: &Listing) -> Self;
    #[must_use]
    fn trade(self, trade: &Trade) -> Self;
}

impl MarketEntry for Entry {
    fn listing(self, listing: &Listing) -> Self {
        self.line("Post", post_link(listing))
    }

    fn trade(self, trade: &Trade) -> Self {
        self.line("Trade", format!("`{}`", trade.id))
            .member("Owner", trade.owner)
            .member("Partner", trade.partner)
    }
}

pub(crate) async fn write(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    key: &str,
    entry: &Entry,
) -> sqlx::Result<bool> {
    mod_log::write(conn, guild, slot, Source::Marketplace, key, entry.post()).await
}

pub(crate) async fn report(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    key: &str,
    entry: &Entry,
    role: Option<RoleId>,
) -> sqlx::Result<bool> {
    let source = Source::MarketplaceReports;
    let mut post = entry.post();
    let Some(role) = role else {
        return mod_log::write(conn, guild, slot, source, key, post).await;
    };
    post.content = Some(format!("<@&{role}>"));
    mod_log::write_to(conn, guild, slot, source, key, post, role).await
}

pub(crate) const fn close_label(reason: CloseReason) -> &'static str {
    match reason {
        CloseReason::Finished => "the owner said that was everything",
        CloseReason::Withdrawn => "closed by the owner",
        CloseReason::Moderator => "closed by a moderator",
        CloseReason::Left => "the owner left the server",
        CloseReason::Deleted => "the thread was deleted",
        CloseReason::Expired => "the owner didn't renew it",
    }
}

pub(crate) async fn closed(
    conn: &mut PgConnection,
    listing: &Listing,
    reason: CloseReason,
) -> sqlx::Result<()> {
    let entry = Entry::new("Post closed")
        .member("Owner", listing.owner)
        .listing(listing)
        .line("Why", close_label(reason));
    let key = format!("closed:{}", listing.id);
    write(conn, listing.guild, listing.slot, &key, &entry).await?;
    Ok(())
}

#[must_use]
pub fn reused(
    listing: &Listing,
    prints: &[Print],
    found: &[(Vec<u8>, Listing)],
) -> Option<Entry> {
    if found.is_empty() {
        return None;
    }
    let entry = Entry::new("Same file or link as on another member's post")
        .member("Owner", listing.owner)
        .listing(listing);
    let lines: Vec<_> = found
        .iter()
        .filter_map(|(hash, post)| {
            let print = prints.iter().find(|print| print.hash == *hash)?;
            let name = truncate(&redact(&print.name), MAX_NAME, "…");
            Some(format!(
                "- {} is on {} by {}",
                escape_markdown(&name),
                post_link(post),
                mention(post.owner)
            ))
        })
        .collect();
    Some(entry.body(&lines.join("\n")))
}

#[must_use]
pub fn changes(old: &Listing, new: &Listing) -> String {
    let labels = old.kind.labels();
    let shipping = |listing: &Listing| {
        listing.terms.map_or_else(String::new, |terms| {
            let mut parts = vec![terms.payer.label()];
            if terms.local_pickup {
                parts.push("local pickup");
            }
            if terms.has_drives {
                parts.push("drives included");
            }
            parts.join(", ")
        })
    };
    let ships_to = |listing: &Listing| listing.ships_to.clone().unwrap_or_default();
    let quote = |text: &str| truncate(&escape_markdown(text), MAX_CHANGE, "…");

    [
        ("Item", old.item.clone(), new.item.clone()),
        (labels.condition, old.condition.clone(), new.condition.clone()),
        (labels.price, old.price.clone(), new.price.clone()),
        (labels.country, old.country.name.to_owned(), new.country.name.to_owned()),
        ("Ships to", ships_to(old), ships_to(new)),
        ("Shipping", shipping(old), shipping(new)),
    ]
    .into_iter()
    .filter(|(_, old, new)| old != new)
    .map(|(label, old, new)| {
        format!("**{label}, before**\n{}\n**After**\n{}", quote(&old), quote(&new))
    })
    .collect::<Vec<_>>()
    .join("\n\n")
}

pub(crate) fn edited(edited: &Edited) -> Option<Entry> {
    let Edited::Done(listings) = edited else {
        return None;
    };
    let (old, new) = &**listings;
    let changes = changes(old, new);
    (!changes.is_empty()).then(|| {
        Entry::new("Post edited")
            .member("Owner", new.owner)
            .listing(new)
            .body(&changes)
    })
}

pub(crate) async fn sides(
    conn: &mut PgConnection,
    trade: &Trade,
    entry: Entry,
) -> sqlx::Result<Entry> {
    let now = Timestamp::now();
    let owner = Member { guild: trade.guild, slot: trade.slot, user: trade.owner };
    let mut entry = entry.trade(trade);
    for (label, user) in
        [("Owner so far", trade.owner), ("Partner so far", trade.partner)]
    {
        let member = Member { user, ..owner };
        let summary = reputation::summary(&mut *conn, member, &TOPICS).await?;
        let line = history::line(&TradeHistory::Shown(summary), None);
        entry = entry.line(label, format!("{line}, {}", account_age(user, now)));
    }
    let between = reputation::between(conn, owner, trade.partner).await?;
    Ok(entry.line("Earlier records between them", between.to_string()))
}
