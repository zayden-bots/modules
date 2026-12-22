use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::umbrella::ADMIN;
use serenity::all::{
    CreateCommand,
    CreateCommandOption,
    FullEvent,
    Message,
    Permissions,
};
use zayden_core::{
    CommandFragment,
    CommandMetadata,
    CronResult,
    EventCtx,
    EventKind,
    HandlerError,
    Identity,
    InvocationCtx,
    Module,
    ModuleCommand,
    OverlapError,
    RegistryBuilder,
    Screen,
    Umbrella,
    as_i64,
};

use crate::commands::{punish, setup};
use crate::state::PunishmentState;
use crate::{cron, screen, store};

const ID: &str = "punishment";

pub struct PunishmentModule {
    state: Arc<PunishmentState>,
}

impl PunishmentModule {
    #[must_use]
    pub fn new() -> Self {
        Self { state: Arc::new(PunishmentState::new()) }
    }
}

impl Default for PunishmentModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for PunishmentModule {
    fn id(&self) -> &'static str {
        ID
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_command(PunishCommand { state: Arc::clone(&self.state) });
        b.add_fragment(SetupFragment { state: Arc::clone(&self.state) })?;
        Ok(())
    }

    fn events(&self) -> &'static [EventKind] {
        &[EventKind::Message, EventKind::TypingStart, EventKind::ThreadDelete]
    }

    async fn screen_message(
        &self,
        cx: &EventCtx<'_>,
        msg: &Message,
    ) -> Result<Screen, HandlerError> {
        // An error here would stop every other module from seeing the message.
        Ok(screen::screen(&self.state, cx, msg).await.unwrap_or_else(|error| {
            tracing::warn!(?error, "punishment screen failed");
            Screen::Pass
        }))
    }

    async fn on_event(
        &self,
        cx: &EventCtx<'_>,
        ev: &FullEvent,
    ) -> Result<(), HandlerError> {
        if let FullEvent::TypingStart { event, .. } = ev {
            screen::typing(&self.state, cx, event).await?;
        } else if let FullEvent::ThreadDelete { thread, .. } = ev
            && store::cancel_thread(&cx.app.db, as_i64(thread.id.get())).await?
        {
            self.state.forget(as_i64(thread.guild_id.get()), cx.me.slot).await;
        }
        Ok(())
    }

    fn entity_jobs(&self, me: Identity) -> Vec<CronResult> {
        vec![cron::cron_job(Arc::clone(&self.state), me)]
    }
}

struct PunishCommand {
    state: Arc<PunishmentState>,
}

#[async_trait]
impl ModuleCommand for PunishCommand {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed(punish::NAME)
    }

    fn definition(&self) -> CreateCommand<'static> {
        punish::definition()
    }

    fn module(&self) -> Option<&'static str> {
        Some(ID)
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        punish::run(&self.state, cx).await.map_err(HandlerError::from)
    }
}

struct SetupFragment {
    state: Arc<PunishmentState>,
}

#[async_trait]
impl CommandFragment for SetupFragment {
    fn umbrella(&self) -> &'static Umbrella {
        &ADMIN
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        setup::definition()
    }

    fn module(&self) -> Option<&'static str> {
        Some(ID)
    }

    fn metadata(&self) -> CommandMetadata {
        CommandMetadata {
            required_perms: Permissions::MANAGE_GUILD,
            ..CommandMetadata::default()
        }
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        setup::run(&self.state, cx).await.map_err(HandlerError::from)
    }
}
