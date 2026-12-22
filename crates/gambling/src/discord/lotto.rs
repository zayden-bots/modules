use async_trait::async_trait;
use contracts::umbrella::ECONOMY;
use serenity::all::CreateCommandOption;
use zayden_core::{CommandFragment, HandlerError, InvocationCtx, Umbrella};

use crate::Commands;

pub(super) struct Lotto;

#[async_trait]
impl CommandFragment for Lotto {
    fn umbrella(&self) -> &'static Umbrella {
        &ECONOMY
    }

    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        Commands::register_lotto()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        Commands::lotto(
            cx.ctx,
            cx.interaction,
            &cx.app.db,
            cx.me.slot,
            cx.me.user_id,
        )
        .await?;
        Ok(())
    }
}
