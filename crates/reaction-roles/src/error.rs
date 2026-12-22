use std::borrow::Cow;

use serenity::all::ReactionConversionError;
use zayden_core::error::{HandlerError, Respond};
use zayden_core::{CoreError, RoleError};

pub type Result<T> = std::result::Result<T, ReactionRoleError>;

#[derive(Debug, thiserror::Error)]
pub enum ReactionRoleError {
    #[error("{}", CoreError::MissingGuildId)]
    MissingGuildId,
    #[error("Reaction is missing user ID")]
    MissingUserId,
    #[error("Invalid message ID: {0}")]
    InvalidMessageId(String),
    #[error("{0} is already mapped on that message")]
    DuplicateMapping(String),
    #[error(transparent)]
    Role(#[from] RoleError),
    #[error("internal error: {0}")]
    Internal(String),
    #[error("Failed to convert emoji to reaction")]
    ReactionConversionError(#[from] ReactionConversionError),
    #[error("serenity: {0:?}")]
    Serenity(#[from] serenity::Error),
    #[error("sqlx: {0:?}")]
    Sqlx(#[from] sqlx::Error),
}

impl Respond for ReactionRoleError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::ReactionConversionError(_)
            | Self::Serenity(_)
            | Self::Sqlx(_)
            | Self::Internal(_) => None,
            Self::Role(error) => error.user_message(),
            Self::MissingGuildId
            | Self::MissingUserId
            | Self::InvalidMessageId(_)
            | Self::DuplicateMapping(_) => Some(Cow::Owned(self.to_string())),
        }
    }
}

impl From<ReactionRoleError> for HandlerError {
    fn from(e: ReactionRoleError) -> Self {
        Self::from_respond(e)
    }
}

impl From<HandlerError> for ReactionRoleError {
    fn from(e: HandlerError) -> Self {
        match e {
            HandlerError::Database(e) => Self::Sqlx(e),
            HandlerError::Discord(e) => Self::Serenity(e),
            HandlerError::Module { .. } => Self::MissingGuildId,
        }
    }
}
