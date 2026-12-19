#[derive(Debug, thiserror::Error)]
pub enum ContractError {
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error("amount must be positive, got {0}")]
    InvalidAmount(i64),
}
