use std::sync::Arc;

use async_trait::async_trait;
use serenity::all::{Event, FullEvent, GuildId, VoiceState};
use zayden_app::presence::VoiceMove;
use zayden_core::{
    EventCtx,
    EventKind,
    HandlerError,
    Module,
    OverlapError,
    RegistryBuilder,
};

use crate::messages::{Happened, Recorder};
use crate::poster::{Memory, Poster};
use crate::queue::Item;
use crate::{joins, voice};

#[derive(Default)]
pub struct LoggingModule {
    memory: Arc<Memory>,
}

impl LoggingModule {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn poster(&self, cx: &EventCtx<'_>) -> Poster {
        Poster {
            http: Arc::clone(&cx.ctx.http),
            app: Arc::clone(&cx.app),
            memory: Arc::clone(&self.memory),
            me: cx.me,
        }
    }

    fn push(&self, cx: &EventCtx<'_>, guild: GuildId, item: Option<Item>) {
        if let Some(item) = item {
            self.poster(cx).push(guild, item);
        }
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
        &[
            EventKind::AuditLogEntry,
            EventKind::GuildMemberAddition,
            EventKind::GuildMemberRemoval,
            EventKind::VoiceStateUpdate,
        ]
    }

    fn observe(&self, cx: &EventCtx<'_>, ev: &Event) {
        let categories = &cx.app.categories;
        let happened = Happened::from_event(ev, cx.me.user_id, categories);
        if happened.is_some_and(|happened| self.memory.messages.push(happened)) {
            tokio::spawn(Recorder(self.poster(cx)).run());
        }
    }

    async fn on_event(
        &self,
        cx: &EventCtx<'_>,
        ev: &FullEvent,
    ) -> Result<(), HandlerError> {
        if let FullEvent::GuildAuditLogEntryCreate { entry, guild_id, .. } = ev {
            // The module that acted logs it, with the member it acted for.
            if entry.user_id != Some(cx.me.user_id) {
                self.push(cx, *guild_id, Item::audited(*guild_id, entry));
            }
        } else if let FullEvent::GuildMemberAddition { new_member, .. } = ev {
            let item = joins::joined(&cx.app, new_member).await?;
            self.push(cx, new_member.guild_id, item);
        } else if let FullEvent::GuildMemberRemoval { guild_id, user, .. } = ev {
            let item = joins::left(&cx.app, *guild_id, user).await?;
            self.push(cx, *guild_id, item);
        }
        Ok(())
    }

    async fn on_voice(
        &self,
        cx: &EventCtx<'_>,
        moved: &VoiceMove,
        state: &VoiceState,
    ) -> Result<(), HandlerError> {
        let Some(guild) = state.guild_id else {
            return Ok(());
        };
        let item = voice::moved(&cx.app, moved, state).await?;
        self.push(cx, guild, item);
        Ok(())
    }
}
