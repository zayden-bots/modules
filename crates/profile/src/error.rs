use std::borrow::Cow;

use zayden_core::error::{HandlerError, Respond};

pub type Result<T, E = ProfileError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("This command only works in a server.")]
    GuildOnly,
    #[error("Bots don't have a profile.")]
    Bot,
    #[error("Only they can see their private profile. Leave out `private`.")]
    NotYours,
    #[error("I can't read privacy choices right now. Please try again later.")]
    Choices(#[source] sqlx::Error),
    #[error("Your privacy choices weren't saved. Please try again.")]
    NotSaved(#[source] sqlx::Error),
}

impl Respond for ProfileError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        Some(Cow::Owned(self.to_string()))
    }
}

impl From<ProfileError> for HandlerError {
    fn from(e: ProfileError) -> Self {
        Self::from_respond(e)
    }
}
