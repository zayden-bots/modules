use async_trait::async_trait;
use serenity::all::{GenericChannelId, GuildId, UserId};
use zayden_app::state::AppState;

use crate::ContractError;

#[async_trait]
pub trait Gathering: Send + Sync {
    /// Who is at the event running in this channel; `None` without one.
    async fn attendees(
        &self,
        app: &AppState,
        guild: GuildId,
        channel: GenericChannelId,
    ) -> Result<Option<Vec<UserId>>, ContractError>;
}
