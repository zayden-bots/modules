use std::borrow::Cow;

use contracts::ContractError;
use zayden_app::error::TaskError;
use zayden_core::error::{HandlerError, Respond};

pub type Result<T, E = CountingError> = std::result::Result<T, E>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PatternError {
    #[error("The pattern is empty.")]
    Empty,
    #[error("Patterns can be at most 200 characters.")]
    TooLong,
    #[error("That isn't a valid regular expression.")]
    Invalid,
    #[error("That pattern is too complex.")]
    TooComplex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RuleError {
    #[error("The count for a rule must be from 1 to 1000000000.")]
    BadN,
    #[error(
        "That would fire too often. At-least and pattern rules can't send messages, pin, lock, react or set the count; messages and locks need every 10 or more counts; pins and set count need every 100 or more."
    )]
    TooFrequent,
    #[error("Rule messages must be 1 to 500 characters.")]
    TemplateLength,
    #[error("Reactions must be a single standard emoji.")]
    BadEmoji,
    #[error(transparent)]
    Pattern(#[from] PatternError),
    #[error(
        "Set count can't run when the count is ruined; use checkpoints instead."
    )]
    SetCountTrigger,
    #[error("The count to set must be from 0 to 1000000.")]
    BadTarget,
}

#[derive(Debug, thiserror::Error)]
pub enum CountingError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Discord(#[from] serenity::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Contract(#[from] ContractError),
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
    #[error("You need the Manage Roles permission to set that role.")]
    NeedManageRoles,
    #[error(
        "Pick a plain role: not @everyone, not a bot or integration role, and without moderation or admin permissions."
    )]
    UnsafeFailRole,
    #[error(
        "That role is above my highest role or yours. Move it lower in Server Settings → Roles."
    )]
    RoleTooHigh,
    #[error("{0}")]
    InvalidRule(#[from] RuleError),
    #[error("That rule needs the {0} option.")]
    RuleMissing(&'static str),
    #[error("Free servers get 3 rules per channel. Zayden Pro unlocks up to 25.")]
    RuleLimitFree,
    #[error("A channel can have at most 25 rules.")]
    RuleLimit,
    #[error("There's no rule with that id in that channel.")]
    RuleNotFound,
    #[error("{0}")]
    InvalidFilter(PatternError),
    #[error("A counting channel can have at most 10 filters.")]
    FilterLimit,
    #[error("That filter already exists in this channel.")]
    FilterExists,
    #[error("There's no filter with that id in this channel.")]
    FilterNotFound,
    #[error("You can have at most 10 notifications per channel.")]
    NotifyLimit,
    #[error("That channel already has the maximum of 50 notifications.")]
    NotifyChannelFull,
    #[error("That count has already been passed in this run.")]
    NotifyBehind,
    #[error("Repeating notifications need to be every 10 or more counts.")]
    NotifyTooFrequent,
    #[error("You already have that notification.")]
    NotifyDuplicate,
    #[error("You don't have a notification with that id.")]
    NotifyNotFound,
    #[error("The goal must be a count number above the current count.")]
    GoalBehind,
    #[error(
        "Timeout roles need 1 to 50 fails and windows and durations of 1 to 43200 minutes."
    )]
    InvalidTimeoutRole,
    #[error("I need the Manage Permissions permission in that channel.")]
    NeedManagePermissions,
    #[error("Liveboards need Zayden Pro.")]
    LiveboardNeedsPro,
    #[error(
        "I need Send Messages and Embed Links in that channel for the liveboard."
    )]
    LiveboardNoAccess,
    #[error("Position roles need Zayden Pro.")]
    PositionRolesNeedPro,
    #[error("A channel can have at most 5 position roles.")]
    PositionRoleLimit,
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
    #[error(
        "The economy is turned off in this server, so saves can't be bought here."
    )]
    EconomyOff,
    #[error(
        "A save costs {0} coins and you don't have enough. Earn coins with /economy daily."
    )]
    NotEnoughCoins(i64),
    #[error("You've already bought a save today. Try again after midnight UTC.")]
    SaveBoughtToday,
    #[error("You already hold the most saves you can (3).")]
    PersonalSavesFull,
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
            | Self::Contract(_)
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
            | Self::WebhookCreateFailed
            | Self::RoleTooHigh
            | Self::InvalidRule(_)
            | Self::RuleMissing(_)
            | Self::RuleLimitFree
            | Self::RuleLimit
            | Self::RuleNotFound
            | Self::InvalidFilter(_)
            | Self::FilterLimit
            | Self::FilterExists
            | Self::FilterNotFound
            | Self::NotifyLimit
            | Self::NotifyChannelFull
            | Self::NotifyBehind
            | Self::NotifyTooFrequent
            | Self::NotifyDuplicate
            | Self::NotifyNotFound
            | Self::GoalBehind
            | Self::InvalidTimeoutRole
            | Self::NeedManagePermissions
            | Self::LiveboardNeedsPro
            | Self::LiveboardNoAccess
            | Self::PositionRolesNeedPro
            | Self::EconomyOff
            | Self::NotEnoughCoins(_)
            | Self::SaveBoughtToday
            | Self::PersonalSavesFull
            | Self::PositionRoleLimit => Some(Cow::Owned(self.to_string())),
        }
    }
}

impl From<TaskError> for CountingError {
    fn from(e: TaskError) -> Self {
        match e {
            TaskError::Sqlx(e) => Self::Database(e),
            TaskError::Json(e) => Self::Json(e),
        }
    }
}

impl From<CountingError> for HandlerError {
    fn from(e: CountingError) -> Self {
        Self::from_respond(e)
    }
}

impl From<CountingError> for ContractError {
    fn from(e: CountingError) -> Self {
        Self::Other(Box::new(e))
    }
}
