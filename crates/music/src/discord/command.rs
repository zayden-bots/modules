use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use serenity::all::CreateCommand;
use songbird::Songbird;
use zayden_core::ctx::InvocationCtx;
use zayden_core::error::HandlerError;
use zayden_core::module::ModuleCommand;

use crate::commands::{Command as MusicCommand, MusicCtx, MusicServices};
use crate::{MusicManager, TrackResolver};

pub(super) struct Music {
    pub(super) songbird: Arc<Songbird>,
    pub(super) manager: Arc<MusicManager>,
    pub(super) resolver: Arc<dyn TrackResolver>,
}

#[async_trait]
impl ModuleCommand for Music {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("music")
    }

    fn module(&self) -> Option<&'static str> {
        Some("music")
    }

    fn definition(&self) -> CreateCommand<'static> {
        MusicCommand::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.interaction.data.options();

        let songbird = Arc::clone(&self.songbird);
        let music = Arc::clone(&self.manager);
        let resolver = Arc::clone(&self.resolver);

        let music_ctx =
            MusicCtx::new(&cx.ctx.http, cx.interaction, cx.me, MusicServices {
                http: Arc::clone(&cx.ctx.http),
                songbird,
                music,
                resolver,
                app: Arc::clone(&cx.app),
                caps: Arc::clone(&cx.caps),
            })?;

        MusicCommand::run(&music_ctx, options).await?;
        Ok(())
    }
}
