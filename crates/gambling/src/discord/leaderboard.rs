use std::borrow::Cow;

use async_trait::async_trait;
use zayden_core::{ComponentCtx, HandlerError, IdMatch, ModuleComponent};

pub(super) struct Leaderboard;

#[async_trait]
impl ModuleComponent for Leaderboard {
    fn module(&self) -> Option<&'static str> {
        Some("gambling")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed("leaderboard"))
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        crate::Leaderboard::run_component(
            cx.ctx,
            cx.interaction,
            &cx.app.db,
            cx.me.slot,
        )
        .await?;
        Ok(())
    }
}
