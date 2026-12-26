use std::borrow::Cow;

use async_trait::async_trait;
use serenity::all::CreateCommand;
use zayden_core::{
    ComponentCtx,
    Guard,
    HandlerError,
    IdMatch,
    InvocationCtx,
    ModuleCommand,
    ModuleComponent,
};

use crate::{Commands, members};

pub(super) struct Shop;

#[async_trait]
impl ModuleCommand for Shop {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("shop")
    }

    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn definition(&self) -> CreateCommand<'static> {
        Commands::register_shop()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let interaction = cx.interaction;
        let options = interaction.data.options();
        let run = Commands::shop(
            cx.ctx,
            interaction,
            options,
            &cx.app.db,
            cx.me.slot,
            &cx.caps,
        )
        .await
        .map_err(HandlerError::from);
        members::after_run(
            &cx.app.db,
            cx.me.slot,
            interaction.guild_id,
            interaction.user().id,
            run,
        )
        .await
    }
}

#[async_trait]
impl ModuleComponent for Shop {
    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed("shop_"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        crate::components::Shop::run_components(
            cx.ctx,
            cx.interaction,
            &cx.app.db,
            cx.me.slot,
        )
        .await?;
        Ok(())
    }
}
