use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use songbird::Songbird;
use zayden_core::Guard;
use zayden_core::ctx::ComponentCtx;
use zayden_core::error::HandlerError;
use zayden_core::module::ModuleComponent;
use zayden_core::scope::IdMatch;

use crate::components::{
    CONTROL_PANEL_PREFIX,
    ControlPanel as MusicControlPanel,
    PanelCtx,
    PanelServices,
    QUEUE_PAGER_PREFIX,
    QueuePager as MusicQueuePager,
};
use crate::{MusicManager, TrackResolver};

pub(super) struct ControlPanel {
    pub(super) songbird: Arc<Songbird>,
    pub(super) music: Arc<MusicManager>,
    pub(super) resolver: Arc<dyn TrackResolver>,
}

#[async_trait]
impl ModuleComponent for ControlPanel {
    fn module(&self) -> Option<&'static str> {
        Some("music")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed(CONTROL_PANEL_PREFIX))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        let songbird = Arc::clone(&self.songbird);
        let music = Arc::clone(&self.music);
        let resolver = Arc::clone(&self.resolver);

        let ctx =
            PanelCtx::new(&cx.ctx.http, cx.interaction, cx.me, PanelServices {
                http: Arc::clone(&cx.ctx.http),
                songbird,
                music,
                resolver,
                app: Arc::clone(&cx.app),
                caps: Arc::clone(&cx.caps),
            })?;

        let action = cx
            .interaction
            .data
            .custom_id
            .strip_prefix(CONTROL_PANEL_PREFIX)
            .unwrap_or_default();

        MusicControlPanel::run(&ctx, action).await?;
        Ok(())
    }
}

pub(super) struct QueuePager {
    pub(super) songbird: Arc<Songbird>,
    pub(super) music: Arc<MusicManager>,
    pub(super) resolver: Arc<dyn TrackResolver>,
}

#[async_trait]
impl ModuleComponent for QueuePager {
    fn module(&self) -> Option<&'static str> {
        Some("music")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed(QUEUE_PAGER_PREFIX))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        let songbird = Arc::clone(&self.songbird);
        let music = Arc::clone(&self.music);
        let resolver = Arc::clone(&self.resolver);

        let ctx =
            PanelCtx::new(&cx.ctx.http, cx.interaction, cx.me, PanelServices {
                http: Arc::clone(&cx.ctx.http),
                songbird,
                music,
                resolver,
                app: Arc::clone(&cx.app),
                caps: Arc::clone(&cx.caps),
            })?;

        let page_suffix = cx
            .interaction
            .data
            .custom_id
            .strip_prefix(QUEUE_PAGER_PREFIX)
            .unwrap_or_default();

        MusicQueuePager::run(&ctx, page_suffix).await?;
        Ok(())
    }
}
