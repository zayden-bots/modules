use async_trait::async_trait;
use jiff::civil::Date;
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
pub use zayden_app::stats::StatPeriod as BoardPeriod;

use crate::ContractError;

pub const MAX_PAGE: u32 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind {
    Server,
    Channel,
    Global,
}

impl ScopeKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Channel => "channel",
            Self::Global => "global",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Server(GuildId),
    Channel { guild: GuildId, channel: GenericChannelId },
    Global,
}

impl Place {
    #[must_use]
    pub const fn kind(&self) -> ScopeKind {
        match self {
            Self::Server(_) => ScopeKind::Server,
            Self::Channel { .. } => ScopeKind::Channel,
            Self::Global => ScopeKind::Global,
        }
    }

    #[must_use]
    pub const fn guild(&self) -> Option<GuildId> {
        match self {
            Self::Server(guild) | Self::Channel { guild, .. } => Some(*guild),
            Self::Global => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    None,
    /// A word after the value, such as `pts`.
    Text(&'static str),
    Emoji(&'static str),
    /// The name of an application emoji.
    AppEmoji(&'static str),
}

#[derive(Debug, Clone, Copy)]
pub struct BoardDef {
    /// Unique across every provider; 1-32 characters of `[a-z0-9._]`.
    pub key: &'static str,
    /// The value of the command's board option.
    pub choice: &'static str,
    pub label: &'static str,
    pub emoji: &'static str,
    pub value_label: &'static str,
    /// Text before the value, such as `"Level "`.
    pub prefix: &'static str,
    pub unit: Unit,
    /// Names of `Entry::extra`, in the same order and of the same length.
    pub extra: &'static [&'static str],
    /// The first is the default.
    pub scopes: &'static [ScopeKind],
    /// The first is the default.
    pub periods: &'static [BoardPeriod],
    /// Footer text on the global scope.
    pub note: Option<&'static str>,
    pub empty: &'static str,
    pub ranks_users: bool,
}

impl PartialEq for BoardDef {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for BoardDef {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardGroup {
    pub name: &'static str,
    pub description: &'static str,
    /// The name of the option that picks a board.
    pub option: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardQuery {
    pub slot: Slot,
    pub board: &'static BoardDef,
    pub place: Place,
    pub period: BoardPeriod,
    /// The first day of a closed week or month; `None` for the running one.
    pub start: Option<Date>,
    /// 1-based.
    pub page: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    User(UserId),
    Channel(GenericChannelId),
    Guild(GuildId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub subject: Subject,
    pub value: i64,
    pub extra: Vec<i64>,
    /// Shown instead of the value and its unit, such as the name of a rank.
    pub text: Option<String>,
    /// The value is still changing, such as a run in progress.
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardPage {
    pub entries: Vec<Entry>,
    pub has_next: bool,
}

#[async_trait]
pub trait BoardProvider: Send + Sync {
    fn group(&self) -> &'static BoardGroup;

    fn boards(&self) -> &'static [BoardDef];

    async fn page(
        &self,
        pool: &PgPool,
        q: &BoardQuery,
    ) -> Result<BoardPage, ContractError>;

    /// 1-based position, in the same order as `page`; `None` when not on the board.
    async fn rank_of(
        &self,
        pool: &PgPool,
        q: &BoardQuery,
        user: UserId,
    ) -> Result<Option<u64>, ContractError>;
}
