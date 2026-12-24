use std::sync::Arc;

use async_trait::async_trait;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

use crate::privacy::PrivacyFeature;
use crate::{ContractError, StatSource};

#[derive(Debug, PartialEq, Eq)]
pub struct SectionInfo {
    /// Its label is the section's title.
    pub feature: PrivacyFeature,
    /// Lowest first.
    pub order: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub label: &'static str,
    pub value: String,
}

/// How far along a member is, drawn as a bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub label: String,
    pub done: i64,
    pub of: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Badge {
    pub label: String,
    /// 0xRRGGBB.
    pub colour: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Section {
    pub fields: Vec<Field>,
    pub progress: Option<Progress>,
    pub badges: Vec<Badge>,
}

impl Section {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.progress.is_none() && self.badges.is_empty()
    }
}

pub struct SectionCx<'a> {
    pub pool: &'a PgPool,
    pub slot: Slot,
    pub guild: GuildId,
    pub user: UserId,
    /// The stat sources that are on in this server.
    pub stats: &'a [Arc<dyn StatSource>],
}

/// One part of a member's profile. It holds only text: names and mentions don't
/// render on the card.
#[async_trait]
pub trait ProfileSection: Send + Sync {
    fn info(&self) -> &'static SectionInfo;

    /// `None` when there is nothing to show. The caller checks privacy.
    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError>;
}
