use std::borrow::Cow;

use async_trait::async_trait;
use serenity::all::CreateCommand;
use zayden_core::{HandlerError, InvocationCtx, ModuleCommand};

use crate::ReactionRoleCommand;

pub(super) struct ReactionRoleCmd;

#[async_trait]
impl ModuleCommand for ReactionRoleCmd {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("reaction_role")
    }

    fn definition(&self) -> CreateCommand<'static> {
        ReactionRoleCommand::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        ReactionRoleCommand::run(
            &cx.ctx.http,
            cx.me.user_id,
            cx.interaction,
            &cx.app.db,
        )
        .await?;
        Ok(())
    }
}
