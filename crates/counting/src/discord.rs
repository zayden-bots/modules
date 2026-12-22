use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::BoardProvider;
use serenity::all::{CreateCommand, FullEvent, GuildId, Message, RoleId, UserId};
use zayden_app::tasks::Task;
use zayden_core::{
    CapabilityBuilder,
    CommandMetadata,
    ComponentCtx,
    EventCtx,
    EventKind,
    HandlerError,
    IdMatch,
    InvocationCtx,
    Module,
    ModuleCommand,
    ModuleComponent,
    OverlapError,
    RegistryBuilder,
    Screen,
    TaskCtx,
    as_i64,
};

use crate::board::CountingBoards;
use crate::commands::{self, Command};
use crate::error::Result;
use crate::state::CountingState;
use crate::tasks::{self, FAIL_ROLE_EXPIRE, FailRolePayload, SYNC, TOPIC};
use crate::{custom_id, events, screen, settings, sync, topic};

pub struct CountingModule {
    state: Arc<CountingState>,
}

impl CountingModule {
    #[must_use]
    pub fn new() -> Self {
        Self { state: Arc::new(CountingState::new()) }
    }
}

impl Default for CountingModule {
    fn default() -> Self {
        Self::new()
    }
}

async fn run_task(
    state: &CountingState,
    cx: &TaskCtx<'_>,
    task: &Task,
) -> Result<()> {
    match task.kind.as_str() {
        SYNC => sync::run(state, cx, &task.key, task.payload()?).await,
        TOPIC => topic::run(state, cx, &task.key, task.payload()?).await,
        FAIL_ROLE_EXPIRE => {
            let payload: FailRolePayload = task.payload()?;
            let removed = cx
                .ctx
                .http
                .remove_member_role(
                    GuildId::new(payload.guild_id),
                    UserId::new(payload.user_id),
                    RoleId::new(payload.role_id),
                    Some("Fail role expired"),
                )
                .await;
            match removed {
                Ok(()) => Ok(()),
                Err(serenity::Error::Http(error))
                    if error.status_code().is_some_and(|status| {
                        matches!(status.as_u16(), 403 | 404)
                    }) =>
                {
                    tracing::debug!(?error, "counting fail role already gone");
                    Ok(())
                },
                Err(error) => Err(error.into()),
            }
        },
        _ => Ok(()),
    }
}

#[async_trait]
impl Module for CountingModule {
    fn id(&self) -> &'static str {
        "counting"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        for command in Command::ALL {
            b.add_command(CountingCommand {
                command,
                state: Arc::clone(&self.state),
            });
        }
        b.add_component(CountingComponent { state: Arc::clone(&self.state) })?;
        Ok(())
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn BoardProvider>(
            "counting",
            Arc::new(CountingBoards::new(Arc::clone(&self.state))),
        );
    }

    fn events(&self) -> &'static [EventKind] {
        &[
            EventKind::Message,
            EventKind::MessageUpdate,
            EventKind::MessageDelete,
            EventKind::ChannelDelete,
        ]
    }

    async fn screen_message(
        &self,
        cx: &EventCtx<'_>,
        msg: &Message,
    ) -> Result<Screen, HandlerError> {
        if let Err(e) = screen::screen(&self.state, cx, msg).await {
            tracing::warn!(error = ?e, "counting screen failed");
        }
        Ok(Screen::Pass)
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "FullEvent is non_exhaustive"
    )]
    async fn on_event(
        &self,
        cx: &EventCtx<'_>,
        ev: &FullEvent,
    ) -> Result<(), HandlerError> {
        let handled = match ev {
            FullEvent::MessageUpdate { event, .. } => {
                events::on_update(&self.state, cx, &event.message).await
            },
            FullEvent::MessageDelete {
                channel_id,
                deleted_message_id,
                guild_id,
                ..
            } => {
                events::on_delete(
                    &self.state,
                    cx,
                    *channel_id,
                    *deleted_message_id,
                    *guild_id,
                )
                .await
            },
            FullEvent::ChannelDelete { channel, .. } => {
                let id = as_i64(channel.id().get());
                let disabled = settings::disable_deleted(&cx.app.db, id).await;
                self.state.config.invalidate(id).await;
                disabled.map(|_| ())
            },
            FullEvent::Message { new_message, .. } if new_message.author.bot() => {
                screen::screen(&self.state, cx, new_message).await
            },
            _ => Ok(()),
        };
        if let Err(e) = handled {
            tracing::warn!(error = ?e, "counting event failed");
        }
        Ok(())
    }

    fn task_kinds(&self) -> &'static [&'static str] {
        tasks::KINDS
    }

    async fn run_task(
        &self,
        cx: &TaskCtx<'_>,
        task: &Task,
    ) -> Result<(), HandlerError> {
        run_task(&self.state, cx, task).await.map_err(HandlerError::from)
    }
}

struct CountingCommand {
    command: Command,
    state: Arc<CountingState>,
}

#[async_trait]
impl ModuleCommand for CountingCommand {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed(self.command.name())
    }

    fn definition(&self) -> CreateCommand<'static> {
        self.command.definition()
    }

    fn module(&self) -> Option<&'static str> {
        Some("counting")
    }

    fn metadata(&self) -> CommandMetadata {
        self.command.metadata()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        commands::run_command(self.command, &self.state, cx)
            .await
            .map_err(HandlerError::from)
    }
}

struct CountingComponent {
    state: Arc<CountingState>,
}

#[async_trait]
impl ModuleComponent for CountingComponent {
    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed(custom_id::PREFIX))
    }

    fn module(&self) -> Option<&'static str> {
        Some("counting")
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        commands::run_component(&self.state, cx).await.map_err(HandlerError::from)
    }
}
