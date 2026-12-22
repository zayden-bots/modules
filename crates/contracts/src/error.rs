#[derive(Debug, thiserror::Error)]
pub enum ContractError {
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error("amount must be positive, got {0}")]
    InvalidAmount(i64),
    #[error("board {0} does not support this query")]
    UnsupportedQuery(&'static str),
    #[error(transparent)]
    Other(Box<dyn std::error::Error + Send + Sync>),
}
