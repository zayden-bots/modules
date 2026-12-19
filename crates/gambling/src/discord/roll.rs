use std::borrow::Cow;

use async_trait::async_trait;
use serenity::all::CreateCommand;
use zayden_core::{CommandMetadata, HandlerError, InvocationCtx, ModuleCommand};

use super::GAME_COOLDOWN;
use crate::Commands;

pub(super) struct Roll;

#[async_trait]
impl ModuleCommand for Roll {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("roll")
    }

    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn metadata(&self) -> CommandMetadata {
        CommandMetadata {
            cooldown: Some(GAME_COOLDOWN),
            ..CommandMetadata::default()
        }
    }

    fn definition(&self) -> CreateCommand<'static> {
        Commands::register_roll()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.interaction.data.options();
        Commands::roll(cx.ctx, cx.interaction, options, &cx.app.db, cx.me.slot)
            .await?;
        Ok(())
    }
}
