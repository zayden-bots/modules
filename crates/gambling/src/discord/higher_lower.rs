use std::borrow::Cow;

use async_trait::async_trait;
use contracts::umbrella::PLAY;
use serenity::all::CreateCommandOption;
use tracing::debug;
use zayden_core::{
    CommandFragment,
    CommandMetadata,
    ComponentCtx,
    HandlerError,
    IdMatch,
    InvocationCtx,
    ModuleComponent,
    Umbrella,
    message_metadata,
};

use super::GAME_COOLDOWN;
use crate::Commands;

pub(super) struct HigherLower;

#[async_trait]
impl CommandFragment for HigherLower {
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
        Commands::register_higher_lower()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.options();
        Commands::higher_lower(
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

#[async_trait]
impl ModuleComponent for HigherLower {
    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed("hol"))
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        let metadata = message_metadata(&cx.interaction.message)?;

        if cx.interaction.user().id != metadata.user.id {
            debug!(
                user_id = %cx.interaction.user().id,
                owner_id = %metadata.user.id,
                "user does not own this higher/lower message; ignoring"
            );
            return Ok(());
        }

        crate::components::HigherLower::run_components(
            cx.ctx,
            cx.interaction,
            &cx.app.db,
            cx.me.slot,
            &cx.caps,
        )
        .await?;
        Ok(())
    }
}
