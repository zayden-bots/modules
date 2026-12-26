use serenity::all::{ComponentInteraction, CreateInteractionResponse, Http};
use sqlx::PgPool;

use super::Components;
use crate::{PostRow, Result, actions};

impl Components {
    pub async fn delete(
        http: &Http,
        interaction: &ComponentInteraction,
        pool: &PgPool,
    ) -> Result<()> {
        PostRow::require_owner(pool, interaction.channel_id, interaction.user().id)
            .await?;

        actions::delete(http, interaction.channel_id, pool).await?;

        interaction
            .create_response(http, CreateInteractionResponse::Acknowledge)
            .await?;

        Ok(())
    }
}
