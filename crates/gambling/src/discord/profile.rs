use async_trait::async_trait;
use contracts::umbrella::ME;
use serenity::all::CreateCommandOption;
use zayden_core::{CommandFragment, HandlerError, InvocationCtx, Umbrella};

use crate::Commands;

pub(super) struct Profile;

#[async_trait]
impl CommandFragment for Profile {
    fn umbrella(&self) -> &'static Umbrella {
        &ME
    }

    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        Commands::register_profile()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.options();
        Commands::profile(
            cx.ctx,
            cx.interaction,
            options,
            &cx.app.db,
            cx.me.slot,
            &cx.caps,
        )
        .await?;
        Ok(())
    }
}
