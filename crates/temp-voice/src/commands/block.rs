use std::collections::HashMap;

use serenity::all::{
    CommandInteraction,
    EditInteractionResponse,
    GuildId,
    Http,
    ResolvedValue,
};
use sqlx::PgPool;
use zayden_app::presence::Presence;

use crate::{TempVoiceError, VoiceChannelRow, actions};

pub(super) async fn block(
    http: &Http,
    interaction: &CommandInteraction,
    pool: &PgPool,
    presence: &Presence,
    mut options: HashMap<&str, ResolvedValue<'_>>,
    guild_id: GuildId,
    row: VoiceChannelRow,
) -> Result<(), TempVoiceError> {
    interaction.defer_ephemeral(http).await?;

    let Some(ResolvedValue::User(user, _)) = options.remove("user") else {
        return Err(TempVoiceError::IneligibleChannel);
    };

    let msg = actions::block(
        http,
        pool,
        presence,
        guild_id,
        row,
        interaction.user().id,
        user.id,
    )
    .await?;

    interaction
        .edit_response(http, EditInteractionResponse::new().content(msg))
        .await?;

    Ok(())
}
