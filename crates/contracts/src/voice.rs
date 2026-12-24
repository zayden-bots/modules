use async_trait::async_trait;
use serenity::all::{ChannelId, UserId};
use sqlx::PgPool;

use crate::ContractError;

/// A member-owned voice channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Room {
    pub owner: UserId,
    pub trusted: Vec<UserId>,
}

impl Room {
    #[must_use]
    pub fn is_run_by(&self, user: UserId) -> bool {
        self.owner == user || self.trusted.contains(&user)
    }
}

#[async_trait]
pub trait Rooms: Send + Sync {
    /// `None` for a channel nobody owns.
    async fn room(
        &self,
        pool: &PgPool,
        channel: ChannelId,
    ) -> Result<Option<Room>, ContractError>;
}
