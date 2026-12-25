use std::sync::Arc;

use contracts::Projection;
use contracts::activity::TASK;
use jiff::SignedDuration;
use sqlx::PgPool;
use tracing::{error, warn};
use zayden_app::tasks::ScheduledTasks;
use zayden_core::{WorkerJob, WorkerJobResult, WorkerModule};

use crate::ledger;

/// Only a bot that stopped running leaves an event this long.
const ABANDONED: SignedDuration = SignedDuration::from_hours(7 * 24);

pub struct ActivityWorker {
    projections: Arc<[Box<dyn Projection>]>,
}

impl ActivityWorker {
    #[must_use]
    pub fn new(projections: Vec<Box<dyn Projection>>) -> Self {
        Self { projections: projections.into() }
    }
}

impl WorkerModule for ActivityWorker {
    fn id(&self) -> &'static str {
        "activity"
    }

    fn jobs(&self) -> Vec<WorkerJobResult> {
        let projections = Arc::clone(&self.projections);
        vec![WorkerJob::new("activity_ledger_check", "0 10 5 * * * *").map(|job| {
            job.set_action(move |cx| {
                let projections = Arc::clone(&projections);
                async move {
                    check(&cx.db, &projections).await;
                    drop_abandoned(&cx.db).await;
                }
            })
        })]
    }
}

async fn check(pool: &PgPool, projections: &[Box<dyn Projection>]) {
    match ledger::check(pool, projections).await {
        Ok(changed) => {
            for ledger::Changed { table, rows } in changed {
                error!(table, rows, "totals don't match the activity ledger");
            }
        },
        Err(e) => error!(error = ?e, "activity ledger check failed"),
    }
}

async fn drop_abandoned(pool: &PgPool) {
    match ScheduledTasks::purge_abandoned(pool, &[TASK], ABANDONED).await {
        Ok(0) => {},
        Ok(events) => warn!(events, "dropped activities no bot delivered"),
        Err(e) => error!(error = ?e, "failed to drop abandoned activities"),
    }
}
