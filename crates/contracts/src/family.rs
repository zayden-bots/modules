use async_trait::async_trait;
use serenity::all::{GuildId, UserId};
use sqlx::PgConnection;

use crate::ContractError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    None,
    Partners,
    ParentChild,
    /// Either one blocked the other.
    Blocked,
}

#[async_trait]
pub trait Kinship: Send + Sync {
    async fn relation(
        &self,
        conn: &mut PgConnection,
        guild: GuildId,
        a: UserId,
        b: UserId,
    ) -> Result<Relation, ContractError>;

    async fn partners(
        &self,
        conn: &mut PgConnection,
        guild: GuildId,
        user: UserId,
    ) -> Result<Vec<UserId>, ContractError>;
}
