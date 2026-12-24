use async_trait::async_trait;
use contracts::umbrella::ECONOMY;
use serenity::all::CreateCommandOption;
use zayden_core::{CommandFragment, HandlerError, InvocationCtx, Umbrella};

use crate::Commands;

pub(super) struct SendCmd;

#[async_trait]
impl CommandFragment for SendCmd {
    fn umbrella(&self) -> &'static Umbrella {
        &ECONOMY
    }

    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        Commands::register_send()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.options();
        Commands::send(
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
