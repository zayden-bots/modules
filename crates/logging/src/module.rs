use std::sync::Arc;

use async_trait::async_trait;
use serenity::all::FullEvent;
use zayden_core::{
    EventCtx,
    EventKind,
    HandlerError,
    Module,
    OverlapError,
    RegistryBuilder,
};

use crate::poster::{Memory, Poster};
use crate::queue::Item;

#[derive(Default)]
pub struct LoggingModule {
    memory: Arc<Memory>,
}

impl LoggingModule {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl Module for LoggingModule {
    fn id(&self) -> &'static str {
        "logging"
    }

    fn register(&self, _b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        Ok(())
    }

    fn events(&self) -> &'static [EventKind] {
        &[EventKind::AuditLogEntry]
    }

    async fn on_event(
        &self,
        cx: &EventCtx<'_>,
        ev: &FullEvent,
    ) -> Result<(), HandlerError> {
        let FullEvent::GuildAuditLogEntryCreate { entry, guild_id, .. } = ev else {
            return Ok(());
        };
        // The module that acted logs it, with the member it acted for.
        if entry.user_id == Some(cx.me.user_id) {
            return Ok(());
        }
        let Some(item) = Item::audited(*guild_id, entry) else {
            return Ok(());
        };
        if self.memory.queue.push(*guild_id, item) {
            let poster = Poster {
                http: Arc::clone(&cx.ctx.http),
                app: Arc::clone(&cx.app),
                memory: Arc::clone(&self.memory),
                me: cx.me,
            };
            tokio::spawn(poster.run(*guild_id));
        }
        Ok(())
    }
}
