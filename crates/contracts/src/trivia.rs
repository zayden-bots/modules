use async_trait::async_trait;
use serenity::all::{GuildId, Http};
use zayden_app::applications::Slot;
use zayden_app::state::AppState;

use crate::ContractError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceInfo {
    /// Stored with sessions, so it never changes.
    pub key: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestionFormat {
    /// `answer` indexes `choices`, which are plain text.
    Choice {
        choices: Vec<String>,
        answer: usize,
    },
    Open {
        accepted: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcedQuestion {
    /// Names the fact asked about, so the engine doesn't repeat it soon.
    pub key: String,
    /// Markdown; names in it are escaped by the source.
    pub body: String,
    pub format: QuestionFormat,
}

pub struct Ask<'a> {
    pub app: &'a AppState,
    pub http: &'a Http,
    pub guild: GuildId,
    pub slot: Slot,
    /// Keys asked here lately, newest first.
    pub recent: &'a [String],
}

#[async_trait]
pub trait QuestionSource: Send + Sync {
    fn info(&self) -> &'static SourceInfo;

    /// `None` when there is nothing new to ask.
    async fn question(
        &self,
        ask: &Ask<'_>,
    ) -> Result<Option<SourcedQuestion>, ContractError>;
}
