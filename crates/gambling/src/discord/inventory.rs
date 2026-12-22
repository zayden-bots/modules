use async_trait::async_trait;
use contracts::umbrella::ECONOMY;
use serenity::all::CreateCommandOption;
use zayden_core::{CommandFragment, HandlerError, InvocationCtx, Umbrella};

use crate::Commands;

pub(super) struct Inventory;

#[async_trait]
impl CommandFragment for Inventory {
    fn umbrella(&self) -> &'static Umbrella {
        &ECONOMY
    }

    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        Commands::register_inventory()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.options();
        Commands::inventory(cx.ctx, cx.interaction, options, &cx.app.db, cx.me.slot)
            .await?;
        Ok(())
    }
}
