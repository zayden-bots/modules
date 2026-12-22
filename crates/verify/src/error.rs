use std::borrow::Cow;

use zayden_core::RoleError;
use zayden_core::error::{HandlerError, Respond};

pub type Result<T> = std::result::Result<T, VerifyError>;

#[derive(Debug, thiserror::Error)]
pub enum VerifyError {
    #[error("This command can only be used by server members.")]
    NotGuildMember,

    #[error(
        "No verification role is configured for this server. An admin can set one on the dashboard under Roles."
    )]
    RoleNotConfigured,

    #[error(
        "I couldn't give you the verification role. Please tell a server admin."
    )]
    NotVerified(#[source] RoleError),

    #[error(
        "I couldn't give them the verification role. Check that I have Manage Roles and that my role is above it."
    )]
    RoleNotGiven(#[source] RoleError),

    #[error(transparent)]
    Discord(#[from] serenity::Error),

    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
}

impl VerifyError {
    /// `not_given` is the variant worded for whoever asked.
    pub(crate) fn from_grant(
        error: RoleError,
        not_given: fn(RoleError) -> Self,
    ) -> Self {
        match error {
            RoleError::Db(error) => Self::Sqlx(error),
            error @ (RoleError::Refused(_) | RoleError::Discord(_)) => {
                not_given(error)
            },
        }
    }
}

impl Respond for VerifyError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::RoleNotGiven(RoleError::Refused(refusal)) => {
                Some(Cow::Owned(format!("{self} {refusal}")))
            },
            Self::NotGuildMember
            | Self::RoleNotConfigured
            | Self::NotVerified(_)
            | Self::RoleNotGiven(_) => Some(Cow::Owned(self.to_string())),
            Self::Discord(_) | Self::Sqlx(_) => None,
        }
    }
}

impl From<VerifyError> for HandlerError {
    fn from(e: VerifyError) -> Self {
        Self::from_respond(e)
    }
}
