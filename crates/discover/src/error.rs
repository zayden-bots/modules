use std::borrow::Cow;
use std::sync::Arc;

use contracts::ContractError;
use zayden_core::error::{HandlerError, Respond};
use zayden_graphics::GraphicsError;

pub type Result<T, E = DiscoverError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("http: {0}")]
    Http(#[from] reqwest::Error),
    #[error("status {0}")]
    Status(u16),
    #[error("rate limited")]
    RateLimited,
    #[error("body too large")]
    TooLarge,
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unexpected response shape: {0}")]
    Shape(&'static str),
    #[error("rejected url from {0}")]
    BadUrl(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FenError {
    #[error("fen too long")]
    TooLong,
    #[error("fen needs 8 ranks")]
    Ranks,
    #[error("rank {0} is not 8 squares wide")]
    RankWidth(u8),
    #[error("unknown piece in rank {0}")]
    Piece(u8),
    #[error("bad side to move")]
    Turn,
    #[error("each side needs exactly one king")]
    Kings,
}

#[derive(Debug, thiserror::Error)]
pub enum DiscoverError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Discord(#[from] serenity::Error),
    #[error(transparent)]
    Contract(#[from] ContractError),
    #[error("render: {0}")]
    Render(Arc<GraphicsError>),
    #[error("{provider} failed: {source}")]
    Fetch {
        provider: &'static str,
        #[source]
        source: Arc<FetchError>,
    },
    #[error("This command only works in a server.")]
    GuildOnly,
    #[error("You need the Manage Server permission to do that.")]
    NotManager,
    #[error("missing command option {0}")]
    MissingOption(&'static str),
    #[error("invalid component id {0:?}")]
    InvalidCustomId(String),
    #[error("The hour must be a whole number from 0 to 23.")]
    InvalidHour,
    #[error("Lichess is busy right now. Try again in a minute.")]
    ChessBusy,
}

impl DiscoverError {
    #[must_use]
    pub fn fetch(provider: &'static str, source: FetchError) -> Self {
        Self::Fetch { provider, source: Arc::new(source) }
    }

    #[must_use]
    pub fn render(source: GraphicsError) -> Self {
        Self::Render(Arc::new(source))
    }
}

impl Respond for DiscoverError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Fetch { provider, .. } => Some(Cow::Owned(format!(
                "I couldn't reach {provider} right now. Try again in a bit."
            ))),
            Self::GuildOnly
            | Self::NotManager
            | Self::InvalidHour
            | Self::ChessBusy => Some(Cow::Owned(self.to_string())),
            Self::Database(_)
            | Self::Discord(_)
            | Self::Contract(_)
            | Self::Render(_)
            | Self::MissingOption(_)
            | Self::InvalidCustomId(_) => None,
        }
    }
}

impl From<DiscoverError> for HandlerError {
    fn from(e: DiscoverError) -> Self {
        Self::from_respond(e)
    }
}
