pub type Result<T, E = PartyError> = std::result::Result<T, E>;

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
    #[error("unknown {field} value {value:?}")]
    UnknownValue { field: &'static str, value: String },
    #[error("seed {file}: {reason}")]
    Seed { file: String, reason: String },
}
