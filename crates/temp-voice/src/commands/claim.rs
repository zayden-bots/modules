use serenity::all::{
    ChannelId,
    CommandInteraction,
    Context,
    EditInteractionResponse,
    GuildId,
};
use sqlx::PgPool;
use zayden_app::presence::Presence;

use crate::{TempVoiceError, VoiceChannelRow, actions};

pub(super) async fn claim(
    ctx: &Context,
    interaction: &CommandInteraction,
    pool: &PgPool,
    presence: &Presence,
    guild_id: GuildId,
    channel_id: ChannelId,
    row: VoiceChannelRow,
) -> Result<(), TempVoiceError> {
    interaction.defer_ephemeral(&ctx.http).await?;

    let msg = actions::claim(
        &ctx.http,
        pool,
        presence,
        guild_id,
        channel_id,
        row,
        interaction.user().id,
    )
    .await?;

    interaction
        .edit_response(&ctx.http, EditInteractionResponse::new().content(msg))
        .await?;

    Ok(())
}
