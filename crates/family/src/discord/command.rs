use std::borrow::Cow;

use async_trait::async_trait;
use serenity::all::{CommandInteraction, CreateCommand};
use zayden_core::Cooldown;
use zayden_core::ctx::InvocationCtx;
use zayden_core::error::HandlerError;
use zayden_core::module::ModuleCommand;

use crate::commands::{Command as FamilyCommand, is_tree};
use crate::tree::TREE_COOLDOWN;

pub(super) struct Family;

#[async_trait]
impl ModuleCommand for Family {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("family")
    }

    fn module(&self) -> Option<&'static str> {
        Some("family")
    }

    fn definition(&self) -> CreateCommand<'static> {
        FamilyCommand::register()
    }

    fn cooldown(&self, interaction: &CommandInteraction) -> Option<Cooldown> {
        is_tree(&interaction.data.options).then_some(TREE_COOLDOWN)
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        FamilyCommand::run(cx).await?;
        Ok(())
    }
}
