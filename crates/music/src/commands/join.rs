use serenity::all::EditInteractionResponse;

use super::MusicCtx;
use crate::error::Result;

pub(super) async fn run(ctx: &MusicCtx<'_>) -> Result<()> {
    ctx.interaction.defer(ctx.http).await?;

    let settings = ctx.settings().await?;
    let (channel_id, _call) = ctx.ensure_session(&settings).await?;

    ctx.interaction
        .edit_response(
            ctx.http,
            EditInteractionResponse::new()
                .content(format!("Joined <#{channel_id}>.")),
        )
        .await?;

    Ok(())
}
