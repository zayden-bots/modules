mod commands;
mod components;

use std::sync::Arc;

use async_trait::async_trait;
use commands::Voice;
use components::{
    VoiceBitrate,
    VoiceBitrateModal,
    VoiceClaim,
    VoiceDelete,
    VoiceKick,
    VoiceKickMenu,
    VoiceLimit,
    VoiceLimitModal,
    VoicePassword,
    VoicePasswordModal,
    VoicePrivacy,
    VoicePrivacyMenu,
    VoiceRegion,
    VoiceRegionMenu,
    VoiceRename,
    VoiceRenameModal,
    VoiceTransfer,
    VoiceTransferMenu,
    VoiceTrust,
    VoiceTrustMenu,
};
use contracts::Rooms;
use serenity::all::VoiceState;
use tracing::error;
use zayden_app::presence::VoiceMove;
use zayden_core::error::HandlerError;
use zayden_core::{
    CapabilityBuilder,
    EventCtx,
    EventKind,
    Module,
    OverlapError,
    RegistryBuilder,
};

use crate::events::voice_state_update::{channel_creator, channel_deleter};
use crate::{MODULE, OwnedRooms};

#[derive(Default)]
pub struct TempVoiceModule;

impl TempVoiceModule {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

#[async_trait]
impl Module for TempVoiceModule {
    fn id(&self) -> &'static str {
        MODULE
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_command(Voice)
            .add_component(VoiceClaim)?
            .add_component(VoiceDelete)?
            .add_component(VoiceRename)?
            .add_component(VoiceLimit)?
            .add_component(VoiceBitrate)?
            .add_component(VoicePassword)?
            .add_component(VoicePrivacy)?
            .add_component(VoiceRegion)?
            .add_component(VoiceTransfer)?
            .add_component(VoiceTrust)?
            .add_component(VoiceKick)?
            .add_component(VoicePrivacyMenu)?
            .add_component(VoiceRegionMenu)?
            .add_component(VoiceTransferMenu)?
            .add_component(VoiceTrustMenu)?
            .add_component(VoiceKickMenu)?
            .add_modal(VoiceRenameModal)?
            .add_modal(VoiceLimitModal)?
            .add_modal(VoiceBitrateModal)?
            .add_modal(VoicePasswordModal)?;

        Ok(())
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn Rooms>(MODULE, Arc::new(OwnedRooms));
    }

    fn events(&self) -> &'static [EventKind] {
        &[EventKind::VoiceStateUpdate]
    }

    async fn on_voice(
        &self,
        cx: &EventCtx<'_>,
        moved: &VoiceMove,
        state: &VoiceState,
    ) -> Result<(), HandlerError> {
        let http = &cx.ctx.http;

        // Both run to the end: a failed creation must not cancel a deletion.
        let (created, deleted) = tokio::join!(
            channel_creator(http, &cx.app, &cx.caps, cx.me.slot, moved, state),
            channel_deleter(http, &cx.app.db, &cx.app.presence, moved),
        );

        if let Err(e) = created {
            error!(module = MODULE, error = ?e, "failed to create a temp voice channel");
        }
        deleted?;

        Ok(())
    }
}
