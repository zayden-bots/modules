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

pub(super) struct RockPaperScissors;

#[async_trait]
impl CommandFragment for RockPaperScissors {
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
        Commands::register_rps()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.options();
        Commands::rps(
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
