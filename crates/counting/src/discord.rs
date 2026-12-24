use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::{BoardProvider, ProfileSection, StatSource};
use serenity::all::{CreateCommand, FullEvent, GuildId, Message, RoleId, UserId};
use zayden_app::tasks::Task;
use zayden_core::{
    CapabilityBuilder,
    CommandMetadata,
    EventCtx,
    EventKind,
    HandlerError,
    InvocationCtx,
    Module,
    ModuleCommand,
    OverlapError,
    RegistryBuilder,
    Screen,
    TaskCtx,
    as_i64,
    strip_now,
};

use crate::board::CountingBoards;
use crate::commands::{self, Command};
use crate::effects::{self, FAIL_RULE};
use crate::error::Result;
use crate::section::CountingSection;
use crate::state::CountingState;
use crate::stats::CountingStats;
use crate::tasks::{self, FAIL_ROLE_EXPIRE, FailRolePayload, SYNC, TOPIC};
use crate::{events, screen, settings, sync, topic};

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

/// Failures are only logged: the platform finishes interrupted removals itself.
async fn expire_fail_role(cx: &TaskCtx<'_>, payload: FailRolePayload) {
    let guild = GuildId::new(payload.guild_id);
    let stripped = strip_now(
        &cx.ctx.http,
        &cx.app.db,
        effects::rule_ref(guild, cx.me.slot, FAIL_RULE),
        UserId::new(payload.user_id),
        RoleId::new(payload.role_id),
    )
    .await;
    if let Err(error) = stripped {
        effects::log_role_error(&error, "fail role expiry");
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
            expire_fail_role(cx, task.payload()?).await;
            Ok(())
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
        Ok(())
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn BoardProvider>(
            "counting",
            Arc::new(CountingBoards::new(Arc::clone(&self.state))),
        );
        caps.offer::<dyn StatSource>("counting", Arc::new(CountingStats));
        caps.offer::<dyn ProfileSection>("counting", Arc::new(CountingSection));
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
