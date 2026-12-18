use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use serenity::all::CreateCommand;
use zayden_app::tasks::Task;
use zayden_core::{
    AutocompleteCtx,
    CommandMetadata,
    ComponentCtx,
    CronResult,
    HandlerError,
    IdMatch,
    Identity,
    InvocationCtx,
    ModalCtx,
    Module,
    ModuleAutocomplete,
    ModuleCommand,
    ModuleComponent,
    ModuleModal,
    OverlapError,
    RegistryBuilder,
    StartCtx,
    TaskCtx,
};

use crate::games::{self, Command, most_likely, trivia};
use crate::rating::Rating;
use crate::state::PartyState;
use crate::{custom_id, qotd, seed, tasks};

pub struct PartyModule {
    state: Arc<PartyState>,
}

impl PartyModule {
    #[must_use]
    pub fn new(rating: Rating) -> Self {
        Self { state: Arc::new(PartyState::new(rating)) }
    }
}

#[async_trait]
impl Module for PartyModule {
    fn id(&self) -> &'static str {
        "party"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        for command in Command::ALL {
            b.add_command(PartyCommand { command, state: Arc::clone(&self.state) });
        }
        b.add_autocomplete(PartyAutocomplete { state: Arc::clone(&self.state) });
        b.add_component(PartyComponent { state: Arc::clone(&self.state) })?;
        b.add_modal(PartyModal { state: Arc::clone(&self.state) })?;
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
        match task.kind.as_str() {
            tasks::MOST_LIKELY_CLOSE => {
                most_likely::run_task(&self.state, cx, task).await?;
            },
            tasks::TRIVIA_CLOSE => {
                trivia::reveal::run_task(&self.state, cx, task).await?;
            },
            _ => {},
        }
        Ok(())
    }

    fn entity_jobs(&self, me: Identity) -> Vec<CronResult> {
        vec![
            qotd::cron::cron_job(Arc::clone(&self.state), me),
            crate::trivia::cron::cron_job(me),
            // Temporary: remove with backfill.rs in the next update.
            trivia::backfill::cron_job(Arc::clone(&self.state), me),
        ]
    }

    fn on_start(&self, cx: &StartCtx<'_>) {
        let pool = cx.app.db.clone();
        tokio::spawn(async move {
            match seed::run(&pool).await {
                Ok(report) => tracing::info!(
                    upserted = report.upserted,
                    retired = report.retired,
                    "party seed applied"
                ),
                Err(error) => tracing::error!(error = ?error, "party seed failed"),
            }
        });
    }
}

struct PartyCommand {
    command: Command,
    state: Arc<PartyState>,
}

#[async_trait]
impl ModuleCommand for PartyCommand {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed(self.command.name())
    }

    fn definition(&self) -> CreateCommand<'static> {
        self.command.definition(self.state.rating)
    }

    fn module(&self) -> Option<&'static str> {
        Some("party")
    }

    fn metadata(&self) -> CommandMetadata {
        self.command.metadata()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        games::run_command(self.command, &self.state, cx)
            .await
            .map_err(HandlerError::from)
    }
}

struct PartyAutocomplete {
    state: Arc<PartyState>,
}

#[async_trait]
impl ModuleAutocomplete for PartyAutocomplete {
    fn command(&self) -> Cow<'static, str> {
        Cow::Borrowed("emote")
    }

    async fn run(&self, cx: &AutocompleteCtx<'_>) -> Result<(), HandlerError> {
        games::run_autocomplete(&self.state, cx).await.map_err(HandlerError::from)
    }
}

struct PartyComponent {
    state: Arc<PartyState>,
}

#[async_trait]
impl ModuleComponent for PartyComponent {
    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed(custom_id::PREFIX))
    }

    fn module(&self) -> Option<&'static str> {
        Some("party")
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        games::run_component(&self.state, cx).await.map_err(HandlerError::from)
    }
}

struct PartyModal {
    state: Arc<PartyState>,
}

#[async_trait]
impl ModuleModal for PartyModal {
    fn module(&self) -> Option<&'static str> {
        Some("party")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed(custom_id::PREFIX))
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        games::run_modal(&self.state, cx).await.map_err(HandlerError::from)
    }
}
