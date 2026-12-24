mod autocomplete;
mod command;

use std::sync::Arc;

use async_trait::async_trait;
use contracts::{BoardProvider, ProfileSection};
use serenity::all::FullEvent;
use tracing::debug;
use zayden_core::error::HandlerError;
use zayden_core::{
    CapabilityBuilder,
    EventCtx,
    EventKind,
    Module,
    ModuleCtx,
    ModuleError,
    OverlapError,
    RegistryBuilder,
    as_i64,
};

use crate::worker::api_from_config;
use crate::{DeadlockApi, DeadlockBoards, DeadlockSection};

pub struct DeadlockModule {
    api: Arc<DeadlockApi>,
}

impl DeadlockModule {
    pub fn from_config(cx: &ModuleCtx<'_>) -> Result<Self, ModuleError> {
        Ok(Self { api: api_from_config(&cx.worker())? })
    }
}

#[async_trait]
impl Module for DeadlockModule {
    fn id(&self) -> &'static str {
        "deadlock"
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        let boards = DeadlockBoards::new(Arc::clone(&self.api));
        caps.offer::<dyn BoardProvider>("deadlock", Arc::new(boards));
        caps.offer::<dyn ProfileSection>("deadlock", Arc::new(DeadlockSection));
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_command(command::Deadlock { api: Arc::clone(&self.api) })
            .add_autocomplete(autocomplete::Deadlock { api: Arc::clone(&self.api) });
        Ok(())
    }

    fn events(&self) -> &'static [EventKind] {
        &[EventKind::GuildMemberRemoval]
    }

    async fn on_event(
        &self,
        cx: &EventCtx<'_>,
        ev: &FullEvent,
    ) -> Result<(), HandlerError> {
        let FullEvent::GuildMemberRemoval { guild_id, user, .. } = ev else {
            return Ok(());
        };

        let removed = crate::db::guild_members::remove(
            &cx.app.db,
            as_i64(guild_id.get()),
            as_i64(user.id.get()),
        )
        .await?;

        if removed {
            debug!(%guild_id, user_id = %user.id, "Reset Deadlock opt-ins after the member left");
        }

        Ok(())
    }
}
