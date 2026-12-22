use std::borrow::Cow;

use zayden_core::error::{HandlerError, Respond};

pub type Result<T> = std::result::Result<T, LevelsError>;

#[derive(Debug, thiserror::Error)]
pub enum LevelsError {
    #[error(transparent)]
    Discord(#[from] serenity::Error),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("this server already has the maximum number of no-XP channels")]
    BlockedChannelsFull,
    #[error("You're not on this board yet.")]
    NotRanked,
    #[error("internal error: {0}")]
    Internal(String),
}

impl Respond for LevelsError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        matches!(self, Self::NotRanked).then(|| Cow::Owned(self.to_string()))
    }
}

impl From<LevelsError> for HandlerError {
    fn from(e: LevelsError) -> Self {
        Self::from_respond(e)
    }
}
