use async_trait::async_trait;
use contracts::umbrella::ADMIN;
use serenity::all::{CreateCommandOption, Permissions};
use zayden_core::{
    CommandFragment,
    CommandMetadata,
    HandlerError,
    InvocationCtx,
    Umbrella,
};

use crate::ReactionRoleCommand;

pub(super) struct ReactionRoleCmd;

#[async_trait]
impl CommandFragment for ReactionRoleCmd {
    fn umbrella(&self) -> &'static Umbrella {
        &ADMIN
    }

    fn metadata(&self) -> CommandMetadata {
        CommandMetadata {
            required_perms: Permissions::MANAGE_ROLES,
            ..CommandMetadata::default()
        }
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        ReactionRoleCommand::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        ReactionRoleCommand::run(
            &cx.ctx.http,
            cx.me.user_id,
            cx.interaction,
            cx.options(),
            &cx.app.db,
            cx.editor(),
        )
        .await?;
        Ok(())
    }
}
