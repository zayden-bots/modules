use async_trait::async_trait;
use contracts::privacy::is_allowed;
use contracts::profile::Field;
use contracts::{
    ContractError,
    PrivacyFeature,
    PrivacyGroup,
    ProfileSection,
    Section,
    SectionCx,
    SectionInfo,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serenity::all::UserId;
use sqlx::PgPool;
use tracing::warn;
use zayden_app::reputation::{self, Member, Record, Summary};
use zayden_core::{FormatNum, as_i64, as_u64};

use crate::fields::Kind;
use crate::store::Trade;

pub const SOLD: &str = "market.sold";
pub const BOUGHT: &str = "market.bought";
pub const SWAPPED: &str = "market.swapped";
pub const TOPICS: [&str; 3] = [SOLD, BOUGHT, SWAPPED];

const HIDDEN: &str = "Trade history hidden";

#[must_use]
pub fn key(trade: i64) -> String {
    format!("market:{trade}")
}

#[must_use]
pub const fn records<'a>(trade: &Trade, key: &'a str) -> [Record<'a>; 2] {
    let (owner, partner) = match trade.kind {
        Kind::Sell => (SOLD, BOUGHT),
        Kind::Trade => (SWAPPED, SWAPPED),
        Kind::Buy => (BOUGHT, SOLD),
    };
    let record = Record {
        guild: trade.guild,
        slot: trade.slot,
        topic: owner,
        key,
        user: trade.owner,
        witness: trade.partner,
    };
    [record, Record {
        topic: partner,
        user: trade.partner,
        witness: trade.owner,
        ..record
    }]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TradeHistory {
    Shown(Summary),
    Hidden,
}

pub async fn load(pool: &PgPool, member: Member) -> sqlx::Result<TradeHistory> {
    let user = UserId::new(as_u64(member.user));
    let shown =
        is_allowed(pool, &INFO.feature, user).await.unwrap_or_else(|error| {
            warn!(?error, "privacy choice not read, trade history hidden");
            false
        });
    if !shown {
        return Ok(TradeHistory::Hidden);
    }
    reputation::summary(pool, member, &TOPICS).await.map(TradeHistory::Shown)
}

fn count(summary: &Summary, topic: &str) -> i64 {
    summary.topics.get(topic).copied().unwrap_or_default()
}

fn parts(summary: &Summary) -> Vec<String> {
    [(SOLD, "sold"), (BOUGHT, "bought"), (SWAPPED, "traded")]
        .into_iter()
        .map(|(topic, word)| (count(summary, topic), word))
        .filter(|(count, _)| *count > 0)
        .map(|(count, word)| format!("{} {word}", count.format()))
        .collect()
}

fn total(summary: &Summary) -> String {
    let trades = if summary.total == 1 { "trade" } else { "trades" };
    let people = if summary.people == 1 { "person" } else { "people" };
    format!(
        "{} confirmed {trades} with {} {people}",
        summary.total.format(),
        summary.people.format()
    )
}

#[must_use]
pub fn line(history: &TradeHistory, joined: Option<Timestamp>) -> String {
    let TradeHistory::Shown(summary) = history else {
        return HIDDEN.to_owned();
    };
    let mut line = if summary.total == 0 {
        "No confirmed trades yet".to_owned()
    } else {
        format!("{} · {}", total(summary), parts(summary).join(", "))
    };
    if let Some(joined) = joined {
        let month =
            joined.to_zoned_datetime(TimeZone::UTC).strftime("%b %Y").to_string();
        line.push_str(" · in this server since ");
        line.push_str(&month);
    }
    line
}

pub static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.trades",
        label: "Trade history",
        description: "How many marketplace trades others confirmed. Also shown on your posts.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 65,
};

pub struct TradeSection;

#[async_trait]
impl ProfileSection for TradeSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let member = Member {
            guild: as_i64(cx.guild.get()),
            slot: cx.slot,
            user: as_i64(cx.user.get()),
        };
        let summary = reputation::summary(cx.pool, member, &TOPICS).await?;
        if summary.total == 0 {
            return Ok(None);
        }
        let fields = vec![
            Field { label: "Confirmed trades", value: summary.total.format() },
            Field { label: "With people", value: summary.people.format() },
            Field { label: "Of these", value: parts(&summary).join(", ") },
        ];
        Ok(Some(Section { fields, ..Section::default() }))
    }
}
