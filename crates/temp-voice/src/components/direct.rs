use serenity::all::{ComponentInteraction, EditInteractionResponse, Http};
use sqlx::PgPool;
use zayden_app::presence::Presence;

use super::{Components, resolve_target_channel};
use crate::{Result, TempVoiceError, actions};

impl Components {
    pub async fn claim(
        http: &Http,
        interaction: &ComponentInteraction,
        pool: &PgPool,
        presence: &Presence,
    ) -> Result<()> {
        interaction.defer_ephemeral(http).await?;

        let (channel_id, row) = resolve_target_channel(
            pool,
            presence,
            interaction.guild_id,
            interaction.channel_id,
            interaction.user().id,
        )
        .await?;

        let guild_id = interaction.guild_id.ok_or(TempVoiceError::MissingGuildId)?;

        let msg = actions::claim(
            http,
            pool,
            presence,
            guild_id,
            channel_id,
            row,
            interaction.user().id,
        )
        .await?;

        interaction
            .edit_response(http, EditInteractionResponse::new().content(msg))
            .await?;

        Ok(())
    }

    pub async fn delete(
        http: &Http,
        interaction: &ComponentInteraction,
        pool: &PgPool,
        presence: &Presence,
    ) -> Result<()> {
        interaction.defer_ephemeral(http).await?;

        let (channel_id, row) = resolve_target_channel(
            pool,
            presence,
            interaction.guild_id,
            interaction.channel_id,
            interaction.user().id,
        )
        .await?;

        let msg =
            actions::delete(http, pool, channel_id, row, interaction.user().id)
                .await?;

        interaction
            .edit_response(http, EditInteractionResponse::new().content(msg))
            .await?;

        Ok(())
    }
}
