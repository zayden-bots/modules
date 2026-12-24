use std::borrow::Cow;

use async_trait::async_trait;
use serenity::all::CreateCommand;
use zayden_core::error::HandlerError;
use zayden_core::{InvocationCtx, ModuleCommand};

use crate::VoiceCommand;

pub(super) struct Voice;

#[async_trait]
impl ModuleCommand for Voice {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("voice")
    }

    fn definition(&self) -> CreateCommand<'static> {
        VoiceCommand::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        VoiceCommand::run(cx.ctx, cx.interaction, &cx.app.db, &cx.app.presence)
            .await?;
        Ok(())
    }
}
