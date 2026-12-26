use std::borrow::Cow;

use zayden_core::error::{HandlerError, Respond};

#[derive(Debug, thiserror::Error)]
pub enum ModerationError {
    #[error("These logs are out of date. Use /moderator logs.")]
    LogsOutOfDate,
    #[error("Only moderators can turn the pages of these logs.")]
    NotModerator,
    #[error(
        "That adds up to a ban, and you need the Ban Members permission for one."
    )]
    CannotBan,
}

impl Respond for ModerationError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        Some(Cow::Owned(self.to_string()))
    }
}

impl From<ModerationError> for HandlerError {
    fn from(e: ModerationError) -> Self {
        Self::from_respond(e)
    }
}
