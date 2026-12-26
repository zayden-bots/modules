use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::{BoardProvider, ProfileSection, StatSource};
use serenity::all::{
    CreateCommandOption,
    CreateEmbed,
    EditMessage,
    GenericChannelId,
    Message,
    MessageId,
};
use zayden_app::tasks::Task;
use zayden_core::{
    CapabilityBuilder,
    CommandFragment,
    CommandMetadata,
    ComponentCtx,
    EventCtx,
    EventKind,
    Guard,
    HandlerError,
    IdMatch,
    InvocationCtx,
    Module,
    ModuleComponent,
    OverlapError,
    RegistryBuilder,
    Screen,
    TaskCtx,
    Umbrella,
    edit_if_present,
};

use crate::board::{ARCADE_BOARDS, ARCADE_STATS};
use crate::commands::{self, Command, cold_embed};
use crate::custom_id::ArcadeId;
use crate::error::Result;
use crate::section::ArcadeSection;
use crate::state::ArcadeState;
use crate::tasks::{self, PIE_EXPIRE, PieMessage, SCRAMBLE_CLOSE, ScramblePayload};
use crate::{custom_id, screen};

pub struct ArcadeModule {
    state: Arc<ArcadeState>,
}

impl ArcadeModule {
    #[must_use]
    pub fn new() -> Self {
        Self { state: Arc::new(ArcadeState::new()) }
    }
}

impl Default for ArcadeModule {
    fn default() -> Self {
        Self::new()
    }
}

async fn close_message(
    cx: &TaskCtx<'_>,
    channel_id: u64,
    message_id: u64,
    embed: CreateEmbed<'static>,
) -> Result<()> {
    let edited = edit_if_present(
        &cx.ctx.http,
        GenericChannelId::new(channel_id),
        MessageId::new(message_id),
        EditMessage::new().embed(embed).components(Vec::new()),
    )
    .await?;
    if !edited {
        tracing::debug!(message_id, "arcade message is gone");
    }
    Ok(())
}

async fn run_task(state: &ArcadeState, cx: &TaskCtx<'_>, task: &Task) -> Result<()> {
    match task.kind.as_str() {
        PIE_EXPIRE => {
            let at: PieMessage = task.payload()?;
            if state.pie_claims.is_claimed(at.message_id) {
                return Ok(());
            }
            close_message(cx, at.channel_id, at.message_id, cold_embed()).await
        },
        SCRAMBLE_CLOSE => {
            let at: ScramblePayload = task.payload()?;
            let _ = state.scrambles.finish(at.channel_id, at.round);
            let embed =
                CreateEmbed::new().title("Word Scramble").description(format!(
                    "⏰ Time's up! The word was **{}**.",
                    at.word.to_ascii_uppercase()
                ));
            close_message(cx, at.channel_id, at.message_id, embed).await
        },
        _ => Ok(()),
    }
}

#[async_trait]
impl Module for ArcadeModule {
    fn id(&self) -> &'static str {
        "arcade"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        for command in Command::ALL {
            b.add_fragment(ArcadeCommand {
                command,
                state: Arc::clone(&self.state),
            })?;
        }
        b.add_component(ArcadeComponent { state: Arc::clone(&self.state) })?;
        Ok(())
    }

    fn events(&self) -> &'static [EventKind] {
        &[EventKind::Message]
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn BoardProvider>("arcade", Arc::new(ARCADE_BOARDS));
        caps.offer::<dyn StatSource>("arcade", Arc::new(ARCADE_STATS));
        caps.offer::<dyn ProfileSection>("arcade", Arc::new(ArcadeSection));
    }

    async fn screen_message(
        &self,
        cx: &EventCtx<'_>,
        msg: &Message,
    ) -> Result<Screen, HandlerError> {
        if let Err(e) = screen::screen(&self.state, cx, msg).await {
            tracing::warn!(error = ?e, "arcade screen failed");
        }
        Ok(Screen::Pass)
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

struct ArcadeCommand {
    command: Command,
    state: Arc<ArcadeState>,
}

#[async_trait]
impl CommandFragment for ArcadeCommand {
    fn umbrella(&self) -> &'static Umbrella {
        self.command.umbrella()
    }

    fn group(&self) -> Option<&'static str> {
        self.command.group()
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        self.command.definition()
    }

    fn module(&self) -> Option<&'static str> {
        Some("arcade")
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

struct ArcadeComponent {
    state: Arc<ArcadeState>,
}

#[async_trait]
impl ModuleComponent for ArcadeComponent {
    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed(custom_id::PREFIX))
    }

    fn guard(&self, custom_id: &str) -> Guard {
        custom_id.parse::<ArcadeId>().map_or(Guard::InHandler, ArcadeId::guard)
    }

    fn module(&self) -> Option<&'static str> {
        Some("arcade")
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        commands::run_component(&self.state, cx).await.map_err(HandlerError::from)
    }
}
