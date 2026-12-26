use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::{BoardProvider, ProfileSection, StatSource};
use serenity::all::{CreateCommand, CreateCommandOption};
use zayden_app::tasks::Task;
use zayden_core::{
    AutocompleteCtx,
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
    TaskCtx,
    Umbrella,
};

use crate::board::{PARTY_BOARDS, PARTY_STATS};
use crate::custom_id::PartyId;
use crate::games::{self, Fragment, most_likely, trivia};
use crate::rating::Rating;
use crate::section::TriviaSection;
use crate::state::PartyState;
use crate::trivia::score;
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
        for fragment in Fragment::ALL {
            b.add_fragment(PartyFragment {
                fragment,
                state: Arc::clone(&self.state),
            })?;
        }
        b.add_command(ReportGif { state: Arc::clone(&self.state) });
        b.add_component(PartyComponent { state: Arc::clone(&self.state) })?;
        b.add_modal(PartyModal { state: Arc::clone(&self.state) })?;
        Ok(())
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn BoardProvider>("party", Arc::new(PARTY_BOARDS));
        caps.offer::<dyn StatSource>("party", Arc::new(PARTY_STATS));
        caps.offer::<dyn ProfileSection>("party", Arc::new(TriviaSection));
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
            tasks::TRIVIA_SCORE => score::run_task(cx, task).await?,
            _ => {},
        }
        Ok(())
    }

    fn entity_jobs(&self, me: Identity) -> Vec<CronResult> {
        vec![
            qotd::cron::cron_job(Arc::clone(&self.state), me),
            score::cron_job(me),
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

struct PartyFragment {
    fragment: Fragment,
    state: Arc<PartyState>,
}

#[async_trait]
impl CommandFragment for PartyFragment {
    fn umbrella(&self) -> &'static Umbrella {
        self.fragment.location().0
    }

    fn group(&self) -> Option<&'static str> {
        self.fragment.location().1
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        self.fragment.definition(self.state.rating)
    }

    fn module(&self) -> Option<&'static str> {
        Some("party")
    }

    fn metadata(&self) -> CommandMetadata {
        self.fragment.metadata()
    }

    async fn autocomplete(
        &self,
        cx: &AutocompleteCtx<'_>,
    ) -> Result<(), HandlerError> {
        games::run_autocomplete(self.fragment, &self.state, cx)
            .await
            .map_err(HandlerError::from)
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        games::run_fragment(self.fragment, &self.state, cx)
            .await
            .map_err(HandlerError::from)
    }
}

struct ReportGif {
    state: Arc<PartyState>,
}

#[async_trait]
impl ModuleCommand for ReportGif {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed(games::REPORT_GIF)
    }

    fn definition(&self) -> CreateCommand<'static> {
        games::report_definition()
    }

    fn module(&self) -> Option<&'static str> {
        Some("party")
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        games::report_command(&self.state, cx).await.map_err(HandlerError::from)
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

    fn guard(&self, custom_id: &str) -> Guard {
        custom_id.parse::<PartyId>().map_or(Guard::InHandler, PartyId::guard)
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

    fn guard(&self, custom_id: &str) -> Guard {
        custom_id.parse::<PartyId>().map_or(Guard::InHandler, PartyId::guard)
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        games::run_modal(&self.state, cx).await.map_err(HandlerError::from)
    }
}
