use async_trait::async_trait;
use contracts::activity::{TASK, deliver};
use contracts::{ActivityCx, ActivityEvent};
use tracing::error;
use zayden_app::tasks::Task;
use zayden_core::{HandlerError, Module, OverlapError, RegistryBuilder, TaskCtx};

const KINDS: &[&str] = &[TASK];

/// Delivers the queued events. A bot needs it as soon as one of its modules queues
/// any.
pub struct ActivityModule;

#[async_trait]
impl Module for ActivityModule {
    fn id(&self) -> &'static str {
        "activity"
    }

    fn register(&self, _b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        Ok(())
    }

    fn task_kinds(&self) -> &'static [&'static str] {
        KINDS
    }

    fn retried_kinds(&self) -> &'static [&'static str] {
        KINDS
    }

    async fn run_task(
        &self,
        cx: &TaskCtx<'_>,
        task: &Task,
    ) -> Result<(), HandlerError> {
        let ev = match task.payload::<ActivityEvent>() {
            Ok(ev) => ev,
            Err(error) => {
                error!(%error, key = task.key, "dropped an unreadable activity");
                return Ok(());
            },
        };
        let cx = ActivityCx { http: &cx.ctx.http, app: &cx.app, caps: &cx.caps };
        deliver(&cx, &ev).await.map_err(HandlerError::new)
    }
}
