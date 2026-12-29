use std::collections::BTreeMap;

use serenity::all::{
    ButtonStyle,
    Colour,
    CreateAllowedMentions,
    CreateButton,
    CreateComponent,
    CreateEmbed,
    CreateEmbedAuthor,
    CreateEmbedFooter,
    UserId,
};
use zayden_core::text::truncate;
use zayden_core::{Post, button, button_row, escape_markdown, limits};

use crate::countries::Country;
use crate::fields::{ITEM, Kind, Payer, SHIPS_TO, Terms};
use crate::ids;
use crate::store::{Listing, Status};

const NOTICE: &str = "Not verified by this server. Deal at your own risk. Shipped items: PayPal Goods & Services only.";
const MAX_AUTHOR: usize = 256;

#[must_use]
pub fn title(kind: Kind, country: &Country, item: &str) -> String {
    let kind = match kind {
        Kind::Sell => "FS",
        Kind::Trade => "FT",
        Kind::Buy => "WTB",
    };
    let title = format!("[{kind}] [{}] {item}", country.code);
    truncate(&title, limits::thread::NAME, "…")
}

#[must_use]
pub const fn tag_keys(kind: Kind, status: Status, country: &Country) -> [&str; 3] {
    let status = match status {
        Status::Posting | Status::Open => "available",
        Status::Pending => "pending",
        Status::Closed => "closed",
    };
    [kind.as_str(), status, country.region.tag()]
}

#[must_use]
pub fn tags(listing: &Listing, known: &BTreeMap<String, i64>) -> Vec<i64> {
    tag_keys(listing.kind, listing.status, listing.country)
        .into_iter()
        .filter_map(|key| known.get(key).copied())
        .collect()
}

const fn colour(status: Status) -> Colour {
    match status {
        Status::Posting | Status::Open => Colour::new(0x0057_f287),
        Status::Pending => Colour::new(0x00fe_e75c),
        Status::Closed => Colour::new(0x0099_aab5),
    }
}

const fn shipping(payer: Payer) -> &'static str {
    match payer {
        Payer::Buyer => "Paid by the buyer",
        Payer::Seller => "Paid by the seller",
        Payer::Split => "Split between both",
        Payer::Pickup => "Pickup only",
    }
}

fn terms_lines(terms: Terms) -> Vec<String> {
    let mut lines = vec![format!("**Shipping:** {}", shipping(terms.payer))];
    if terms.local_pickup {
        lines.push("**Local pickup:** Possible".to_owned());
    }
    if terms.has_drives {
        lines.push("**Drives:** Included, wiped according to the owner".to_owned());
    }
    lines
}

#[must_use]
pub fn description(listing: &Listing) -> String {
    let labels = listing.kind.labels();
    let mut lines = vec![
        format!("**{ITEM}:** {}", escape_markdown(&listing.item)),
        format!("**{}**\n{}", labels.condition, escape_markdown(&listing.condition)),
        format!("**{}**\n{}", labels.price, escape_markdown(&listing.price)),
        format!("**{}:** {}", labels.country, listing.country.name),
    ];
    if let Some(ships_to) = &listing.ships_to {
        lines.push(format!("**{SHIPS_TO}:** {}", escape_markdown(ships_to)));
    }
    if let Some(terms) = listing.terms {
        lines.extend(terms_lines(terms));
    }
    lines.join("\n")
}

pub fn embed(listing: &Listing, owner: &str, history: &str) -> CreateEmbed<'static> {
    CreateEmbed::new()
        .author(CreateEmbedAuthor::new(truncate(owner, MAX_AUTHOR, "…")))
        .description(description(listing))
        // Apart from the text, where a member could write a line that looks the
        // same.
        .field("Trade history", history.to_owned(), false)
        .colour(colour(listing.status))
        .footer(CreateEmbedFooter::new(NOTICE))
}

#[must_use]
pub const fn sold_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Sell => "Sold",
        Kind::Trade => "Traded",
        Kind::Buy => "Bought",
    }
}

#[must_use]
pub fn owner_buttons(listing: &Listing) -> Vec<CreateButton<'static>> {
    let own = |id: &str, label: &'static str, style| {
        button(format!("{id}{}", listing.id), label, style)
    };
    let close = own(ids::CLOSE, "Close", ButtonStyle::Danger);
    match listing.status {
        Status::Posting | Status::Open => vec![
            own(ids::EDIT, "Edit", ButtonStyle::Secondary),
            own(ids::TAGS, "Tags", ButtonStyle::Secondary),
            own(ids::SOLD, sold_label(listing.kind), ButtonStyle::Success),
            close,
        ],
        Status::Pending => vec![close],
        Status::Closed => Vec::new(),
    }
}

#[must_use]
pub fn buttons(listing: &Listing) -> Vec<CreateComponent<'static>> {
    let mut row = Vec::new();
    if listing.status != Status::Closed {
        row.push(button(ids::INTERESTED, "I'm interested", ButtonStyle::Primary));
    }
    row.push(button(ids::HISTORY, "Trade history", ButtonStyle::Secondary));
    row.push(button(ids::REPORT, "Report", ButtonStyle::Secondary));
    [row, owner_buttons(listing)]
        .into_iter()
        .filter(|row| !row.is_empty())
        .map(button_row)
        .collect()
}

#[must_use]
pub fn first_message(
    listing: &Listing,
    owner_name: &str,
    history: &str,
    link: Option<&str>,
) -> Post<'static> {
    let owner = UserId::new(listing.owner.cast_unsigned());
    let content = link
        .map_or_else(|| format!("<@{owner}>"), |link| format!("<@{owner}>\n{link}"));
    let mut post = Post::content(content)
        .embed(embed(listing, owner_name, history))
        .allowed_mentions(CreateAllowedMentions::new().users(vec![owner]));
    post.components = buttons(listing);
    post
}
