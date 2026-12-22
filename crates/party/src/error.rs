use std::borrow::Cow;

use zayden_core::error::{HandlerError, Respond};

use crate::kind::PromptKind;

pub type Result<T, E = PartyError> = std::result::Result<T, E>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RoundError {
    #[error("This round has ended.")]
    Ended,
    #[error("Only the host can do that.")]
    NotHost,
    #[error("You're already in.")]
    AlreadyJoined,
    #[error("This round is full.")]
    Full,
    #[error("At least 2 players need to join first.")]
    NotEnoughPlayers,
    #[error("Only players who joined can vote.")]
    NotAPlayer,
    #[error("You can only vote for players who joined.")]
    InvalidTarget,
    #[error("Voting hasn't started yet.")]
    NotVoting,
    #[error("Joining is closed.")]
    NotJoining,
    #[error("You already answered.")]
    AlreadyAnswered,
    #[error("You already paid your respects.")]
    AlreadyPaid,
    #[error("That isn't a valid choice.")]
    InvalidChoice,
    #[error("Reveal the answer first.")]
    NotRevealed,
    #[error("You wrote this question, so you can't answer it.")]
    HostCannotAnswer,
}

#[derive(Debug, thiserror::Error)]
pub enum PartyError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("prompt not found")]
    NotFound,
    #[error("prompt text must be 1-500 characters")]
    InvalidBody,
    #[error(
        "trivia needs 2-4 choices of 1-100 characters and an answer index among them"
    )]
    InvalidTrivia,
    #[error("trivia data is only allowed on trivia prompts")]
    UnexpectedTrivia,
    #[error("QOTD hour must be a whole number from 0 to 23 (UTC)")]
    InvalidQotdHour,
    #[error("this prompt changed since you loaded it; reload to see the new text")]
    Changed,
    #[error(
        "this server already has 500 custom prompts; turn some off or edit them instead"
    )]
    DeckFull,
    #[error("unknown {field} value {value:?}")]
    UnknownValue { field: &'static str, value: String },
    #[error("seed {file}: {reason}")]
    Seed { file: String, reason: String },
    #[error(transparent)]
    Discord(#[from] serenity::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Round(#[from] RoundError),
    #[error("{0} prompts are turned off in this server.")]
    KindDisabled(PromptKind),
    #[error("There are no {0} prompts available right now.")]
    EmptyDeck(PromptKind),
    #[error("This command only works in a server.")]
    GuildOnly,
    #[error(
        "Give 2 to 20 options separated by commas or |, each at most 100 characters."
    )]
    InvalidChoices,
    #[error("There's nobody to spin to. Mention a player.")]
    NoSpinTarget,
    #[error("I can't read this channel. Mention a player instead.")]
    NoChannelAccess,
    #[error("Pick someone other than yourself or a bot.")]
    InvalidTarget,
    #[error("invalid component id {0:?}")]
    InvalidCustomId(String),
    #[error("missing command option {0}")]
    MissingOption(&'static str),
    #[error("You need the Manage Server permission to do that.")]
    NotManager,
    #[error("Only staff with Manage Messages can write one-off trivia questions.")]
    NotTriviaStaff,
    #[error("QOTD isn't set up here yet. Use /admin qotd setup first.")]
    QotdNotSetUp,
    #[error("I couldn't post in the QOTD channel. Check my permissions there.")]
    QotdPostFailed,
    #[error("That action isn't available here.")]
    UnknownAction,
    #[error("That action has no GIFs in that style.")]
    StyleUnavailable,
    #[error("That message has no GIF to report.")]
    NoGif,
    #[error("You can only report GIFs posted by /fun emote.")]
    NotOurMessage,
    #[error("You can report one GIF a minute.")]
    ReportCooldown,
    #[error("Only members with Manage Server can mark trivia answers.")]
    NotStaff,
    #[error("Answers must be 1–100 characters.")]
    InvalidAnswer,
    #[error("Reveal time must be between 10 seconds and 1 week.")]
    InvalidRevealSecs,
    #[error("A server can have at most 10 trivia tiers.")]
    TooManyTiers,
    #[error("That role is already used by another tier.")]
    TierRoleTaken,
    #[error(
        "Use either wrong choices (multiple choice) or extra accepted answers (open-ended), not both."
    )]
    OpenWithChoices,
    #[error("That role can't be used.")]
    InvalidRole,
    #[error(
        "Each trivia role must be different: tiers, weekly and monthly can't share a role."
    )]
    RoleOverlap,
    #[error("You need Manage Roles to set trivia roles.")]
    NeedsManageRoles,
    #[error("That role is above your highest role.")]
    RoleTooHigh,
    #[error(
        "Questions need 1–500 characters and an answer; use up to 3 wrong choices, or up to 10 accepted answers of 1–100 characters."
    )]
    InvalidQuestion,
    #[error(
        "Set a review channel with /admin trivia review-channel to ask a custom question without an answer."
    )]
    CustomNeedsReview,
    #[error(transparent)]
    Ai(#[from] ai::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("http: {0}")]
    Http(#[from] reqwest::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0} returned no image")]
    Empty(&'static str),
    #[error("{0} returned a url outside its host")]
    BadUrl(&'static str),
    #[error("{0} type {1} is not allowlisted")]
    NotAllowed(&'static str, &'static str),
    #[error("{0} is not configured")]
    Unconfigured(&'static str),
    #[error("response body too large")]
    TooLarge,
}

impl Respond for PartyError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Round(_)
            | Self::KindDisabled(_)
            | Self::EmptyDeck(_)
            | Self::GuildOnly
            | Self::InvalidChoices
            | Self::NoSpinTarget
            | Self::NoChannelAccess
            | Self::InvalidTarget
            | Self::InvalidBody
            | Self::InvalidQotdHour
            | Self::Changed
            | Self::DeckFull
            | Self::NotManager
            | Self::NotTriviaStaff
            | Self::QotdNotSetUp
            | Self::QotdPostFailed
            | Self::UnknownAction
            | Self::StyleUnavailable
            | Self::NoGif
            | Self::NotOurMessage
            | Self::ReportCooldown
            | Self::NotStaff
            | Self::InvalidAnswer
            | Self::InvalidRevealSecs
            | Self::TooManyTiers
            | Self::TierRoleTaken
            | Self::OpenWithChoices
            | Self::InvalidRole
            | Self::RoleOverlap
            | Self::NeedsManageRoles
            | Self::RoleTooHigh
            | Self::InvalidQuestion
            | Self::CustomNeedsReview
            | Self::NotFound => Some(Cow::Owned(self.to_string())),
            Self::Database(_)
            | Self::Ai(_)
            | Self::Discord(_)
            | Self::Json(_)
            | Self::Seed { .. }
            | Self::UnknownValue { .. }
            | Self::InvalidTrivia
            | Self::UnexpectedTrivia
            | Self::InvalidCustomId(_)
            | Self::MissingOption(_) => None,
        }
    }
}

impl From<PartyError> for HandlerError {
    fn from(e: PartyError) -> Self {
        Self::from_respond(e)
    }
}
