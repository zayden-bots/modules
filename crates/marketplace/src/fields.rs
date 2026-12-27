use serde::{Deserialize, Serialize};
use zayden_core::is_discord_cdn;

use crate::contact::{has_email, has_phone};
use crate::countries::{self, Country};
use crate::error::Problem;

pub const MAX_ITEM: u16 = 80;
pub const MAX_CONDITION: u16 = 600;
pub const MAX_PRICE: u16 = 300;
pub const MAX_BUDGET: u16 = 100;
pub const MAX_COUNTRY: u16 = 60;
pub const MAX_SHIPS_TO: u16 = 100;
pub const MAX_LINK: u16 = 300;
pub const MAX_FILES: u8 = 10;
/// For the video, and again for all other files together.
pub const MAX_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Sell,
    Trade,
    Buy,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Sell, Self::Trade, Self::Buy];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sell => "sell",
            Self::Trade => "trade",
            Self::Buy => "buy",
        }
    }

    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == key)
    }

    #[must_use]
    pub const fn form(self) -> &'static str {
        match self {
            Self::Sell => "market.sell",
            Self::Trade => "market.trade",
            Self::Buy => "market.buy",
        }
    }

    #[must_use]
    pub const fn labels(self) -> Labels {
        match self {
            Self::Sell => Labels {
                condition: "Condition and faults",
                price: "Price and currency",
                country: "Ships from",
            },
            Self::Trade => Labels {
                condition: "Condition and faults",
                price: "What you want for it",
                country: "Ships from",
            },
            Self::Buy => Labels {
                condition: "Condition accepted",
                price: "Budget and currency",
                country: "Ship to",
            },
        }
    }

    #[must_use]
    pub const fn max_price(self) -> u16 {
        match self {
            Self::Sell | Self::Trade => MAX_PRICE,
            Self::Buy => MAX_BUDGET,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Labels {
    pub condition: &'static str,
    pub price: &'static str,
    pub country: &'static str,
}

pub const ITEM: &str = "Item";
pub const SHIPS_TO: &str = "Ships to";
pub const VIDEO_LINK: &str = "Video link";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    pub item: String,
    pub condition: String,
    pub price: String,
    pub country: String,
    /// Empty on a Buy post, which only has a destination.
    #[serde(default)]
    pub ships_to: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub item: String,
    pub condition: String,
    pub price: String,
    pub country: &'static Country,
    pub ships_to: Option<String>,
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn paragraphs(text: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for line in text.trim().lines().map(str::trim_end) {
        if !line.is_empty() || lines.last().is_some_and(|last| !last.is_empty()) {
            lines.push(line);
        }
    }
    lines.join("\n")
}

impl Details {
    pub fn check(&self, kind: Kind) -> Result<Checked, Problem> {
        let labels = kind.labels();
        let mut fields = vec![
            (ITEM, &self.item),
            (labels.condition, &self.condition),
            (labels.price, &self.price),
            (labels.country, &self.country),
        ];
        if kind != Kind::Buy {
            fields.push((SHIPS_TO, &self.ships_to));
        }
        for (label, text) in fields {
            if text.trim().is_empty() {
                return Err(Problem::Blank(label));
            }
            if has_email(text) {
                return Err(Problem::Email(label));
            }
            if has_phone(text) {
                return Err(Problem::Phone(label));
            }
        }
        if kind == Kind::Sell && !self.price.chars().any(char::is_numeric) {
            return Err(Problem::NoPrice);
        }
        let country = countries::find(&self.country)
            .ok_or_else(|| Problem::UnknownCountry(one_line(&self.country)))?;

        Ok(Checked {
            item: one_line(&self.item),
            condition: paragraphs(&self.condition),
            price: paragraphs(&self.price),
            country,
            ships_to: (kind != Kind::Buy).then(|| one_line(&self.ships_to)),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Payer {
    Buyer,
    Seller,
    Split,
    /// Nothing is shipped.
    Pickup,
}

impl Payer {
    pub const ALL: [Self; 4] =
        [Self::Buyer, Self::Seller, Self::Split, Self::Pickup];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Buyer => "buyer",
            Self::Seller => "seller",
            Self::Split => "split",
            Self::Pickup => "pickup",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Buyer => "The buyer",
            Self::Seller => "The seller",
            Self::Split => "Both, split between them",
            Self::Pickup => "Nobody, pickup only",
        }
    }

    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|payer| payer.as_str() == key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    pub payer: Payer,
    pub local_pickup: bool,
    pub has_drives: bool,
}

pub const LOCAL_PICKUP: &str = "local_pickup";
pub const HAS_DRIVES: &str = "has_drives";
pub const WIPED: &str = "wiped";

impl Terms {
    pub fn check(payer: Option<&str>, options: &[&str]) -> Result<Self, Problem> {
        let payer = payer.and_then(Payer::parse).ok_or(Problem::NoPayer)?;
        let has_drives = options.contains(&HAS_DRIVES);
        if has_drives && !options.contains(&WIPED) {
            return Err(Problem::NotWiped);
        }
        Ok(Self { payer, local_pickup: options.contains(&LOCAL_PICKUP), has_drives })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Upload<'a> {
    pub name: &'a str,
    pub content_type: Option<&'a str>,
    pub size: u64,
}

impl Upload<'_> {
    fn essence(&self) -> String {
        let kind = self.content_type.unwrap_or_default();
        kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
    }

    fn is_video(&self) -> bool {
        self.essence().starts_with("video/")
    }

    fn is_welcome(&self) -> bool {
        let essence = self.essence();
        self.is_video()
            || essence.starts_with("image/")
            || essence == "application/pdf"
            || (essence.starts_with("text/") && essence != "text/html")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Media {
    pub video: Option<usize>,
    pub others: Vec<usize>,
    pub link: Option<String>,
}

fn check_link(link: &str) -> Result<Option<String>, Problem> {
    let link = link.trim();
    if link.is_empty() {
        return Ok(None);
    }
    // Other scripts have letters that look like a slash or turn the text around.
    let odd =
        |c: char| !c.is_ascii_graphic() || matches!(c, '<' | '>' | '`' | '|' | '\\');
    let rest = link.strip_prefix("https://").ok_or(Problem::BadLink)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // Before an @ stands a name, so the link would lead elsewhere than it seems.
    if link.contains(odd) || host.contains('@') {
        return Err(Problem::BadLink);
    }
    let name = host.split(':').next().unwrap_or_default();
    if name.ends_with('.') || !name.trim_start_matches('.').contains('.') {
        return Err(Problem::BadLink);
    }
    if is_discord_cdn(link) {
        return Err(Problem::DiscordLink);
    }
    if has_email(link) {
        return Err(Problem::Email(VIDEO_LINK));
    }
    Ok(Some(link.to_owned()))
}

pub fn check_media(
    uploads: &[Upload<'_>],
    link: &str,
    has_drives: bool,
) -> Result<Media, Problem> {
    if let Some(file) = uploads.iter().find(|file| !file.is_welcome()) {
        return Err(Problem::FileType(one_line(file.name)));
    }
    let link = check_link(link)?;

    let video = uploads.iter().position(Upload::is_video);
    if video.is_none() && link.is_none() {
        return Err(Problem::NoVideo);
    }
    let others: Vec<usize> =
        (0..uploads.len()).filter(|index| Some(*index) != video).collect();
    if has_drives && others.is_empty() {
        return Err(Problem::NoDriveFile);
    }

    let size = |index: &usize| uploads.get(*index).map_or(0, |file| file.size);
    if video.as_ref().map_or(0, size) > MAX_BYTES {
        return Err(Problem::VideoTooLarge);
    }
    if others.iter().map(size).sum::<u64>() > MAX_BYTES {
        return Err(Problem::FilesTooLarge);
    }
    Ok(Media { video, others, link })
}
