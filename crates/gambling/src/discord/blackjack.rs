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
use crate::components::BlackjackCustomId;

pub(super) struct Blackjack;

#[async_trait]
impl CommandFragment for Blackjack {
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
        Commands::register_blackjack()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.options();
        Commands::blackjack(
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
impl ModuleComponent for Blackjack {
    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed("blackjack"))
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        let metadata = message_metadata(&cx.interaction.message)?;

        if cx.interaction.user().id != metadata.user.id {
            debug!(
                user_id = %cx.interaction.user().id,
                owner_id = %metadata.user.id,
                "user does not own this blackjack message; ignoring"
            );
            return Ok(());
        }

        match cx.interaction.data.custom_id.parse::<BlackjackCustomId>()? {
            BlackjackCustomId::Hit => {
                crate::components::Blackjack::hit(
                    cx.ctx,
                    cx.interaction,
                    &cx.app.db,
                    cx.me.slot,
                    &cx.caps,
                )
                .await?;
            },
            BlackjackCustomId::Stand => {
                crate::components::Blackjack::stand(
                    cx.ctx,
                    cx.interaction,
                    &cx.app.db,
                    cx.me.slot,
                    &cx.caps,
                )
                .await?;
            },
            BlackjackCustomId::Double => {
                crate::components::Blackjack::double(
                    cx.ctx,
                    cx.interaction,
                    &cx.app.db,
                    cx.me.slot,
                    &cx.caps,
                )
                .await?;
            },
            BlackjackCustomId::Split => {
                crate::components::Blackjack::split(
                    cx.ctx,
                    cx.interaction,
                    &cx.app.db,
                    cx.me.slot,
                )
                .await?;
            },
            BlackjackCustomId::Surrender => {
                crate::components::Blackjack::surrender(
                    cx.ctx,
                    cx.interaction,
                    &cx.app.db,
                    cx.me.slot,
                    &cx.caps,
                )
                .await?;
            },
            BlackjackCustomId::Hand { .. } | BlackjackCustomId::Dealer { .. } => {
                debug!(
                    custom_id = %cx.interaction.data.custom_id,
                    "ignoring click on a blackjack status badge"
                );
            },
        }

        Ok(())
    }
}
