use async_trait::async_trait;
use contracts::{ContractError, Room, Rooms};
use serenity::all::ChannelId;
use sqlx::PgPool;

use crate::VoiceChannelRow;

pub struct OwnedRooms;

#[async_trait]
impl Rooms for OwnedRooms {
    async fn room(
        &self,
        pool: &PgPool,
        channel: ChannelId,
    ) -> Result<Option<Room>, ContractError> {
        let row = VoiceChannelRow::get(pool, channel).await?;

        // A manager's `/voice` in a public channel saves that as a persistent one.
        Ok(row.filter(|row| !row.is_persistent()).map(|row| Room {
            owner: row.owner_id(),
            trusted: row.trusted_ids().into_iter().collect(),
        }))
    }
}
