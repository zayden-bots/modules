use std::borrow::Cow;

use async_trait::async_trait;
use zayden_core::Guard;
use zayden_core::ctx::{ComponentCtx, ModalCtx};
use zayden_core::error::HandlerError;
use zayden_core::module::{ModuleComponent, ModuleModal};
use zayden_core::scope::IdMatch;

use crate::MODULE;
use crate::components::{self, Components};

pub(super) struct VoiceClaim;

#[async_trait]
impl ModuleComponent for VoiceClaim {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::CLAIM))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::claim(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceDelete;

#[async_trait]
impl ModuleComponent for VoiceDelete {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::DELETE))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::delete(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceRename;

#[async_trait]
impl ModuleComponent for VoiceRename {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::RENAME))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::rename(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceLimit;

#[async_trait]
impl ModuleComponent for VoiceLimit {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::LIMIT))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::limit(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceBitrate;

#[async_trait]
impl ModuleComponent for VoiceBitrate {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::BITRATE))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::bitrate(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoicePassword;

#[async_trait]
impl ModuleComponent for VoicePassword {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::PASSWORD))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::password(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoicePrivacy;

#[async_trait]
impl ModuleComponent for VoicePrivacy {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::PRIVACY))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::privacy(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceRegion;

#[async_trait]
impl ModuleComponent for VoiceRegion {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::REGION))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::region(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceTransfer;

#[async_trait]
impl ModuleComponent for VoiceTransfer {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::TRANSFER))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::transfer(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceTrust;

#[async_trait]
impl ModuleComponent for VoiceTrust {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::TRUST))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::trust(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceKick;

#[async_trait]
impl ModuleComponent for VoiceKick {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::KICK))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::kick(&cx.ctx.http, cx.interaction, &cx.app.db, &cx.app.presence)
            .await?;

        Ok(())
    }
}

pub(super) struct VoicePrivacyMenu;

#[async_trait]
impl ModuleComponent for VoicePrivacyMenu {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::PRIVACY_MENU))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::privacy_menu(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceRegionMenu;

#[async_trait]
impl ModuleComponent for VoiceRegionMenu {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::REGION_MENU))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::region_menu(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceTransferMenu;

#[async_trait]
impl ModuleComponent for VoiceTransferMenu {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::TRANSFER_MENU))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::transfer_menu(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceTrustMenu;

#[async_trait]
impl ModuleComponent for VoiceTrustMenu {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::TRUST_MENU))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::trust_menu(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceKickMenu;

#[async_trait]
impl ModuleComponent for VoiceKickMenu {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::KICK_MENU))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::kick_menu(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceRenameModal;

#[async_trait]
impl ModuleModal for VoiceRenameModal {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::RENAME))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        Components::rename_submit(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceLimitModal;

#[async_trait]
impl ModuleModal for VoiceLimitModal {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::LIMIT))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        Components::limit_submit(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoiceBitrateModal;

#[async_trait]
impl ModuleModal for VoiceBitrateModal {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::BITRATE))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        Components::bitrate_submit(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}

pub(super) struct VoicePasswordModal;

#[async_trait]
impl ModuleModal for VoicePasswordModal {
    fn module(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(components::PASSWORD))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        Components::password_submit(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.db,
            &cx.app.presence,
        )
        .await?;

        Ok(())
    }
}
