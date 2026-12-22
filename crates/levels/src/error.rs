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
}

impl Respond for LevelsError {}

impl From<LevelsError> for HandlerError {
    fn from(e: LevelsError) -> Self {
        Self::from_respond(e)
    }
}
