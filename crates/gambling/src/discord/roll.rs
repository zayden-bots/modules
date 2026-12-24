use async_trait::async_trait;
use contracts::umbrella::PLAY;
use serenity::all::CreateCommandOption;
use zayden_core::{
    CommandFragment,
    CommandMetadata,
    HandlerError,
    InvocationCtx,
    Umbrella,
};

use super::GAME_COOLDOWN;
use crate::Commands;

pub(super) struct Roll;

#[async_trait]
impl CommandFragment for Roll {
    fn umbrella(&self) -> &'static Umbrella {
        &PLAY
    }

    fn group(&self) -> Option<&'static str> {
        Some("casino")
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

    fn definition(&self) -> CreateCommandOption<'static> {
        Commands::register_roll()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.options();
        Commands::roll(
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
