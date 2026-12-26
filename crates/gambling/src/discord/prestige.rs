use std::borrow::Cow;

use async_trait::async_trait;
use contracts::umbrella::ECONOMY;
use serenity::all::CreateCommandOption;
use zayden_core::{
    CommandFragment,
    ComponentCtx,
    Guard,
    HandlerError,
    IdMatch,
    InvocationCtx,
    ModuleComponent,
    Umbrella,
};

use crate::Commands;
use crate::components::PrestigeCustomId;

pub(super) struct Prestige;

#[async_trait]
impl CommandFragment for Prestige {
    fn umbrella(&self) -> &'static Umbrella {
        &ECONOMY
    }

    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        Commands::register_prestige()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        Commands::prestige(cx.ctx, cx.interaction, &cx.app.db, cx.me.slot).await?;
        Ok(())
    }
}

#[async_trait]
impl ModuleComponent for Prestige {
    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed("prestige"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Invoker
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        match cx.interaction.data.custom_id.parse::<PrestigeCustomId>()? {
            PrestigeCustomId::Confirm => {
                Commands::confirm_prestige(
                    cx.ctx,
                    cx.interaction,
                    &cx.app.db,
                    cx.me.slot,
                    cx.app.zayden_id,
                )
                .await?;
            },
            PrestigeCustomId::Cancel => {
                Commands::cancel_prestige(cx.ctx, cx.interaction).await?;
            },
        }

        Ok(())
    }
}
