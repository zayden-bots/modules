use std::borrow::Cow;

use async_trait::async_trait;
use zayden_core::Guard;
use zayden_core::ctx::ComponentCtx;
use zayden_core::error::HandlerError;
use zayden_core::module::ModuleComponent;
use zayden_core::scope::IdMatch;

use crate::commands::{UNLINK_CANCEL_ID, UNLINK_CONFIRM_PREFIX, UnlinkCommand};

pub(super) struct UnlinkConfirm;

#[async_trait]
impl ModuleComponent for UnlinkConfirm {
    fn module(&self) -> Option<&'static str> {
        Some("accounts")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed(UNLINK_CONFIRM_PREFIX))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        UnlinkCommand::confirm(cx.ctx, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

pub(super) struct UnlinkCancel;

#[async_trait]
impl ModuleComponent for UnlinkCancel {
    fn module(&self) -> Option<&'static str> {
        Some("accounts")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(UNLINK_CANCEL_ID))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        UnlinkCommand::cancel(cx.ctx, cx.interaction).await?;
        Ok(())
    }
}
