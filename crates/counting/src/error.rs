use std::borrow::Cow;

use zayden_core::error::{HandlerError, Respond};

pub type Result<T, E = CountingError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum CountingError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Discord(#[from] serenity::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("This command only works in a server.")]
    GuildOnly,
    #[error("You need the Manage Server permission to do that.")]
    NotManager,
    #[error("missing command option {0}")]
    MissingOption(&'static str),
    #[error("invalid component id {0:?}")]
    InvalidCustomId(String),
    #[error("That channel isn't a counting channel.")]
    NotCountingChannel,
    #[error(
        "Counting isn't set up here. An admin can use /counting-config channel add."
    )]
    NoCountingChannels,
    #[error("Free servers get 1 counting channel. Zayden Pro unlocks up to 5.")]
    ChannelLimitFree,
    #[error("A server can have at most 5 counting channels.")]
    ChannelLimit,
    #[error("You need at least one whole save to donate.")]
    NotEnoughSaves,
    #[error("This server's saves are already full.")]
    GuildSavesFull,
    #[error("The server save cap must be from 1 to 5.")]
    InvalidCap,
    #[error("Consecutive must be from 0 to 10.")]
    InvalidConsecutive,
    #[error("Fail role duration must be from 0 to 43200 minutes.")]
    InvalidDuration,
    #[error("You need the Manage Roles permission to set a fail role.")]
    NeedManageRoles,
    #[error(
        "Pick a plain role for the fail role: not @everyone, not a bot or integration role, and without moderation or admin permissions."
    )]
    UnsafeFailRole,
    #[error("That number isn't in this channel's sequence.")]
    NotInSequence,
    #[error("That number is too large to set for this sequence.")]
    CountTooLarge,
    #[error("That sequence can't be written in this channel's number system.")]
    Unrepresentable,
    #[error("Step can't be 0.")]
    InvalidStep,
    #[error("Checkpoints must be every 0 to 1000000 counts.")]
    InvalidCheckpoint,
    #[error("Cooldown must be from 0 to 86400 seconds.")]
    InvalidCooldown,
    #[error("A channel can have at most 25 bypass roles.")]
    BypassRoleLimit,
    #[error("Webhook reposts need Zayden Pro.")]
    WebhookNeedsPro,
    #[error("I need the Manage Webhooks permission in that channel.")]
    NeedManageWebhooks,
    #[error("I couldn't create a webhook in that channel. It may already have 15.")]
    WebhookCreateFailed,
    #[error("math render failed: {0}")]
    MathRender(String),
    #[error(transparent)]
    Graphics(#[from] zayden_graphics::GraphicsError),
}

impl Respond for CountingError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Database(_)
            | Self::Discord(_)
            | Self::Json(_)
            | Self::MathRender(_)
            | Self::Graphics(_)
            | Self::MissingOption(_)
            | Self::InvalidCustomId(_) => None,
            Self::GuildOnly
            | Self::NotManager
            | Self::NotCountingChannel
            | Self::NoCountingChannels
            | Self::ChannelLimitFree
            | Self::ChannelLimit
            | Self::NotEnoughSaves
            | Self::GuildSavesFull
            | Self::InvalidCap
            | Self::InvalidConsecutive
            | Self::InvalidDuration
            | Self::NeedManageRoles
            | Self::UnsafeFailRole
            | Self::NotInSequence
            | Self::CountTooLarge
            | Self::Unrepresentable
            | Self::InvalidStep
            | Self::InvalidCheckpoint
            | Self::InvalidCooldown
            | Self::BypassRoleLimit
            | Self::WebhookNeedsPro
            | Self::NeedManageWebhooks
            | Self::WebhookCreateFailed => Some(Cow::Owned(self.to_string())),
        }
    }
}

impl From<CountingError> for HandlerError {
    fn from(e: CountingError) -> Self {
        Self::from_respond(e)
    }
}
