use std::borrow::Cow;

use contracts::ContractError;
use zayden_core::error::{HandlerError, Respond};

pub type Result<T, E = LeaderboardError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum LeaderboardError {
    #[error(transparent)]
    Contract(#[from] ContractError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Payload(#[from] serde_json::Error),
    #[error(transparent)]
    Discord(#[from] serenity::Error),
    #[error("This command only works in a server.")]
    GuildOnly,
    #[error("This leaderboard is out of date. Use /top.")]
    OutOfDate,
    #[error("This board is turned off for this server.")]
    TurnedOff,
    #[error("{label} can only be shown for: {supported}.")]
    Unsupported { label: &'static str, supported: String },
    #[error("{0} doesn't rank members.")]
    NoMembers(&'static str),
    #[error("You're not on this board yet.")]
    NotRanked,
    #[error("{0} isn't on this board yet.")]
    MemberNotRanked(String),
    #[error("They keep their place on leaderboards private.")]
    Hidden,
}

impl Respond for LeaderboardError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::GuildOnly
            | Self::OutOfDate
            | Self::TurnedOff
            | Self::Unsupported { .. }
            | Self::NoMembers(_)
            | Self::NotRanked
            | Self::MemberNotRanked(_)
            | Self::Hidden => Some(Cow::Owned(self.to_string())),
            Self::Contract(_)
            | Self::Db(_)
            | Self::Payload(_)
            | Self::Discord(_) => None,
        }
    }
}

impl From<LeaderboardError> for HandlerError {
    fn from(e: LeaderboardError) -> Self {
        Self::from_respond(e)
    }
}
