use std::borrow::Cow;

use contracts::ContractError;
use zayden_core::error::{HandlerError, Respond};

pub type Result<T, E = ArcadeError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum ArcadeError {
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
    #[error("That isn't a letter.")]
    NotALetter,
    #[error("This isn't your game. Start your own with /play arcade hangman.")]
    NotYourGame,
    #[error("You already guessed that letter.")]
    AlreadyGuessed,
    #[error("This game is over.")]
    GameOver,
    #[error("This game expired. Start a new one.")]
    GameExpired,
    #[error("There are no words available right now.")]
    NoWords,
    #[error("A scramble is already running in this channel.")]
    ScrambleRunning,
    #[error("Someone else caught this pie first.")]
    PieTaken,
    #[error("A server can have at most 10 pie channels.")]
    TooManyPieChannels,
    #[error("Pie chance must be a whole number from 0 to 100.")]
    InvalidRate,
    #[error("You're not on this leaderboard yet.")]
    NotRanked,
}

impl Respond for ArcadeError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::GuildOnly
            | Self::NotManager
            | Self::NotALetter
            | Self::NotYourGame
            | Self::AlreadyGuessed
            | Self::GameOver
            | Self::GameExpired
            | Self::NoWords
            | Self::ScrambleRunning
            | Self::PieTaken
            | Self::TooManyPieChannels
            | Self::InvalidRate
            | Self::NotRanked => Some(Cow::Owned(self.to_string())),
            Self::Database(_)
            | Self::Discord(_)
            | Self::Json(_)
            | Self::MissingOption(_)
            | Self::InvalidCustomId(_) => None,
        }
    }
}

impl From<ArcadeError> for HandlerError {
    fn from(e: ArcadeError) -> Self {
        Self::from_respond(e)
    }
}

impl From<ArcadeError> for ContractError {
    fn from(e: ArcadeError) -> Self {
        Self::Other(Box::new(e))
    }
}
