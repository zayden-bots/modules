use async_trait::async_trait;
use contracts::umbrella::ECONOMY;
use serenity::all::CreateCommandOption;
use zayden_core::{CommandFragment, HandlerError, InvocationCtx, Umbrella};

use crate::Commands;

pub(super) struct Goals;

#[async_trait]
impl CommandFragment for Goals {
    fn umbrella(&self) -> &'static Umbrella {
        &ECONOMY
    }

    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        Commands::register_goals()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        Commands::goals(cx.ctx, cx.interaction, &cx.app.db, cx.me.slot, &cx.caps)
            .await?;
        Ok(())
    }
}
