use std::borrow::Cow;

use async_trait::async_trait;
use contracts::umbrella::PLAY;
use serenity::all::CreateCommandOption;
use zayden_core::{
    CommandFragment,
    CommandMetadata,
    ComponentCtx,
    Guard,
    HandlerError,
    IdMatch,
    InvocationCtx,
    ModuleComponent,
    Umbrella,
};

use super::GAME_COOLDOWN;
use crate::Commands;
use crate::components::TicTacToeCustomId;

pub(super) struct TicTacToe;

#[async_trait]
impl CommandFragment for TicTacToe {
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
        Commands::register_tictactoe()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.options();
        Commands::tictactoe(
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
impl ModuleComponent for TicTacToe {
    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed("ttt"))
    }

    fn guard(&self, custom_id: &str) -> Guard {
        custom_id
            .parse::<TicTacToeCustomId>()
            .map_or(Guard::InHandler, TicTacToeCustomId::guard)
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        crate::components::TicTacToe::run_component(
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
