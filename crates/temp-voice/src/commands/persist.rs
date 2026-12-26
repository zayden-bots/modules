use serenity::all::{CommandInteraction, EditInteractionResponse, GuildId, Http};
use zayden_app::state::AppState;
use zayden_core::as_i64;

use crate::staff::{PersistAccess, is_staff};
use crate::{Result, TempVoiceError, VoiceChannelRow, actions};

pub(super) async fn persist(
    http: &Http,
    interaction: &CommandInteraction,
    app: &AppState,
    guild_id: GuildId,
    row: VoiceChannelRow,
) -> Result<()> {
    interaction.defer_ephemeral(http).await?;

    let member = interaction.member().ok_or(TempVoiceError::MissingGuildId)?;
    let access = if is_staff(http, guild_id, member).await? {
        PersistAccess::Any
    } else {
        let settings = app.settings.temp_voice.get(as_i64(guild_id.get())).await?;
        PersistAccess::by_role(&member.roles, &settings.persistent_role_ids)
    };

    let msg = actions::persist(
        http,
        &app.db,
        guild_id,
        row,
        interaction.user().id,
        access,
    )
    .await?;

    interaction
        .edit_response(http, EditInteractionResponse::new().content(msg))
        .await?;

    Ok(())
}
