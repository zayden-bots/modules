use async_trait::async_trait;
use serenity::all::{FullEvent, GuildCreateGuild, Permissions};
use zayden_core::{
    CommandMetadata,
    EventCtx,
    EventKind,
    HandlerError,
    Module,
    OverlapError,
    RegistryBuilder,
};

mod infraction;
mod logs;
mod restrict;
mod rules;

use infraction::Infraction;
use logs::{Logs, LogsPager};
use restrict::Restrict;
use rules::RulesCommand;

use crate::lifted::LiftedBans;

fn moderator_metadata() -> CommandMetadata {
    CommandMetadata {
        required_perms: Permissions::MODERATE_MEMBERS,
        ..CommandMetadata::default()
    }
}

pub struct ModerationModule;

impl ModerationModule {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for ModerationModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for ModerationModule {
    fn id(&self) -> &'static str {
        "moderation"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_fragment(Infraction)?
            .add_fragment(Logs)?
            .add_fragment(Restrict)?
            .add_fragment(RulesCommand)?
            .add_component(LogsPager)?;
        Ok(())
    }

    fn events(&self) -> &'static [EventKind] {
        &[EventKind::AuditLogEntry, EventKind::GuildCreate]
    }

    async fn on_event(
        &self,
        cx: &EventCtx<'_>,
        ev: &FullEvent,
    ) -> Result<(), HandlerError> {
        let lifted = LiftedBans {
            pool: &cx.app.db,
            settings: &cx.app.settings.moderation,
            me: cx.me.user_id,
        };
        if let FullEvent::GuildAuditLogEntryCreate { entry, guild_id, .. } = ev {
            lifted.read(*guild_id, entry).await?;
        }
        if let FullEvent::GuildCreate {
            guild: GuildCreateGuild::Available(guild),
            ..
        } = ev
        {
            lifted.catch_up(&cx.ctx.http, guild.id).await?;
        }
        Ok(())
    }
}
