use std::borrow::Cow;

use contracts::ContractError;
use zayden_core::error::{HandlerError, Respond};
use zayden_core::roles::RoleError;

use crate::badges::{MAX_BADGES, MAX_NAME};
use crate::rules::MAX_RULES;

pub type Result<T, E = MilestoneError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum MilestoneError {
    #[error(transparent)]
    Contract(#[from] ContractError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Discord(#[from] serenity::Error),
    #[error(transparent)]
    Payload(#[from] serde_json::Error),
    #[error(transparent)]
    Role(#[from] RoleError),
    #[error("This command only works in a server.")]
    GuildOnly,
    #[error("That is turned off for this server.")]
    TurnedOff,
    #[error("That milestone already gives that role.")]
    Exists,
    #[error("This server already has {MAX_RULES} milestones. Remove one first.")]
    Full,
    #[error("There is no such milestone. See `/admin milestones list`.")]
    NotFound,
    #[error("Say which number members have to reach, as `value`.")]
    ValueMissing,
}

#[derive(Debug, thiserror::Error)]
pub enum BadgeError {
    #[error("A badge name needs 1 to {MAX_NAME} characters.")]
    Name,
    #[error("That isn't a colour.")]
    Colour,
    #[error("The goal has to be 1 or more.")]
    Threshold,
    #[error("This server already has a badge with that name.")]
    Exists,
    #[error("This server already has {MAX_BADGES} badges. Remove one first.")]
    Full,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl Respond for MilestoneError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::GuildOnly
            | Self::TurnedOff
            | Self::Exists
            | Self::Full
            | Self::NotFound
            | Self::ValueMissing => Some(Cow::Owned(self.to_string())),
            Self::Role(error) => error.user_message(),
            Self::Contract(_)
            | Self::Db(_)
            | Self::Discord(_)
            | Self::Payload(_) => None,
        }
    }
}

impl From<MilestoneError> for HandlerError {
    fn from(e: MilestoneError) -> Self {
        Self::from_respond(e)
    }
}
