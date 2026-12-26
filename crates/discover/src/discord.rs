use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::umbrella::ADMIN;
use contracts::{BoardProvider, StatSource};
use serenity::all::{CreateCommand, CreateCommandOption, Permissions};
use zayden_core::{
    CapabilityBuilder,
    CommandFragment,
    CommandMetadata,
    ComponentCtx,
    CronResult,
    Guard,
    HandlerError,
    IdMatch,
    Identity,
    InvocationCtx,
    ModalCtx,
    Module,
    ModuleCommand,
    ModuleComponent,
    ModuleModal,
    OverlapError,
    RegistryBuilder,
    StartCtx,
    Umbrella,
};

use crate::board::{CHESS_BOARDS, CHESS_STATS};
use crate::commands::{self, Command, config};
use crate::state::DiscoverState;
use crate::{cron, custom_id};

pub struct DiscoverModule {
    state: Arc<DiscoverState>,
}

impl DiscoverModule {
    #[must_use]
    pub fn new() -> Self {
        Self { state: Arc::new(DiscoverState::new()) }
    }
}

impl Default for DiscoverModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for DiscoverModule {
    fn id(&self) -> &'static str {
        "discover"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        for command in Command::ALL {
            b.add_command(DiscoverCommand {
                command,
                state: Arc::clone(&self.state),
            });
        }
        b.add_fragment(DiscoverConfig)?;
        b.add_component(DiscoverComponent { state: Arc::clone(&self.state) })?;
        b.add_modal(DiscoverModal { state: Arc::clone(&self.state) })?;
        Ok(())
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn BoardProvider>("discover", Arc::new(CHESS_BOARDS));
        caps.offer::<dyn StatSource>("discover", Arc::new(CHESS_STATS));
    }

    fn entity_jobs(&self, me: Identity) -> Vec<CronResult> {
        vec![
            cron::chess_job(Arc::clone(&self.state), me),
            cron::freegames_job(Arc::clone(&self.state), me),
        ]
    }

    fn on_start(&self, cx: &StartCtx<'_>) {
        self.state.set_app(Arc::clone(&cx.app));
        self.state.set_caps(Arc::clone(&cx.caps));
    }
}

struct DiscoverCommand {
    command: Command,
    state: Arc<DiscoverState>,
}

#[async_trait]
impl ModuleCommand for DiscoverCommand {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed(self.command.name())
    }

    fn definition(&self) -> CreateCommand<'static> {
        self.command.definition()
    }

    fn module(&self) -> Option<&'static str> {
        Some("discover")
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

struct DiscoverConfig;

#[async_trait]
impl CommandFragment for DiscoverConfig {
    fn umbrella(&self) -> &'static Umbrella {
        &ADMIN
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        config::definition()
    }

    fn module(&self) -> Option<&'static str> {
        Some("discover")
    }

    fn metadata(&self) -> CommandMetadata {
        CommandMetadata {
            required_perms: Permissions::MANAGE_GUILD,
            ..CommandMetadata::default()
        }
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        config::run(cx).await.map_err(HandlerError::from)
    }
}

struct DiscoverComponent {
    state: Arc<DiscoverState>,
}

#[async_trait]
impl ModuleComponent for DiscoverComponent {
    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed(custom_id::PREFIX))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    fn module(&self) -> Option<&'static str> {
        Some("discover")
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        commands::run_component(&self.state, cx).await.map_err(HandlerError::from)
    }
}

struct DiscoverModal {
    state: Arc<DiscoverState>,
}

#[async_trait]
impl ModuleModal for DiscoverModal {
    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed(custom_id::PREFIX))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    fn module(&self) -> Option<&'static str> {
        Some("discover")
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        commands::run_modal(&self.state, cx).await.map_err(HandlerError::from)
    }
}
