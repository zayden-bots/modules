use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use deadlock_api::{DeadlockApiError, DeadlockClient};
use jiff::Timestamp;
use sqlx::PgPool;
use tracing::{debug, error, info, warn};
use zayden_app::tasks::{PLATFORM_STALE_AFTER, ScheduledTasks};
use zayden_core::{CronCtx, WorkerJob, WorkerJobResult};

use crate::announce::announce_ready;
use crate::briefing::{self, BriefingOutcome};
use crate::client::DeadlockApi;
use crate::deliver::deliver;
use crate::error::DeadlockError;
use crate::match_poll::{self, PollMode, SummaryJob};
use crate::patch_watch::{self, WatchOutcome};
use crate::rank_poll::{self, SquadEvent};
use crate::report_fetch::SteamLedger;
use crate::{gc, report_fetch, squad_deliver, tasks};

pub struct DeadlockPatchCron;

impl DeadlockPatchCron {
    pub fn cron_job(api: Arc<DeadlockApi>) -> WorkerJobResult {
        WorkerJob::new("deadlock_patch_watch", "0 */5 * * * * *").map(|job| {
            job.set_action(move |cx| {
                let api = Arc::clone(&api);

                async move {
                    watch(&api, &cx.db).await;

                    announce(cx).await;
                }
            })
        })
    }
}

async fn announce(cx: CronCtx) {
    if let Err(e) = announce_ready(&cx).await {
        error!(error = ?e, "deadlock: failed to announce patches");
    }
}

pub struct DeadlockMatchCron;

impl DeadlockMatchCron {
    pub fn cron_job(api: Arc<DeadlockApi>) -> WorkerJobResult {
        let last_sweep = Arc::new(AtomicI64::new(i64::MIN));

        WorkerJob::new("deadlock_match_poll", "0 */3 * * * * *").map(|job| {
            job.set_action(move |cx| {
                let api = Arc::clone(&api);
                let last_sweep = Arc::clone(&last_sweep);

                async move {
                    let now = Timestamp::now();
                    let stored = last_sweep.load(Ordering::Relaxed);
                    let last = (stored != i64::MIN)
                        .then(|| Timestamp::from_second(stored).ok())
                        .flatten();
                    let mode = if match_poll::sweep_due(last, now) {
                        PollMode::Sweep
                    } else {
                        PollMode::Recent
                    };

                    match match_poll::poll(&api, &cx.db, now, mode).await {
                        Ok((outcome, jobs)) => {
                            if mode == PollMode::Sweep {
                                last_sweep.store(now.as_second(), Ordering::Relaxed);
                            }

                            if mode == PollMode::Sweep && outcome.recovered > 0 {
                                info!(?outcome, "deadlock: match sweep finished");
                            } else {
                                debug!(?outcome, "deadlock: match poll finished");
                            }

                            if !jobs.is_empty() {
                                summarize(cx, api, jobs).await;
                            }
                        },
                        Err(DeadlockError::Api(
                            e @ DeadlockApiError::Busy { .. },
                        )) => {
                            debug!(error = %e, "deadlock: match poll deferred, deadlock-api is busy");
                        },
                        Err(e) if e.is_transient() => {
                            warn!(error = %e, "deadlock: match poll deferred, deadlock-api unavailable");
                        },
                        Err(e) => error!(error = ?e, "deadlock: match poll failed"),
                    }
                }
            })
        })
    }
}

async fn summarize(cx: CronCtx, api: Arc<DeadlockApi>, jobs: Vec<SummaryJob>) {
    match deliver(&cx, &api, jobs).await {
        Ok(outcome) => debug!(?outcome, "deadlock: match summaries delivered"),
        Err(e) => error!(error = ?e, "deadlock: failed to deliver match summaries"),
    }
}

pub struct DeadlockReportCron;

impl DeadlockReportCron {
    pub fn cron_job(
        api: Arc<DeadlockApi>,
        client: Arc<DeadlockClient>,
    ) -> WorkerJobResult {
        let ledger = Arc::new(SteamLedger::default());

        WorkerJob::new("deadlock_report_fetch", "20 * * * * * *").map(|job| {
            job.set_action(move |cx| {
                let api = Arc::clone(&api);
                let client = Arc::clone(&client);
                let ledger = Arc::clone(&ledger);

                async move {
                    match report_fetch::run(
                        &client,
                        &api,
                        &cx.db,
                        &ledger,
                        Timestamp::now(),
                    )
                    .await
                    {
                        Ok((outcome, jobs)) => {
                            if outcome.claimed == 0 && outcome.expired == 0 {
                                debug!("deadlock: no report waits due");
                            } else {
                                info!(?outcome, "deadlock: report fetch finished");
                            }

                            if !jobs.is_empty() {
                                summarize(cx, api, jobs).await;
                            }
                        },
                        Err(e) if e.is_transient() => {
                            warn!(error = %e, "deadlock: report fetch deferred, deadlock-api unavailable");
                        },
                        Err(e) => error!(error = ?e, "deadlock: report fetch failed"),
                    }
                }
            })
        })
    }
}

pub struct DeadlockRankCron;

impl DeadlockRankCron {
    pub fn cron_job(api: Arc<DeadlockApi>) -> WorkerJobResult {
        WorkerJob::new("deadlock_rank_poll", "0 7,37 * * * * *").map(|job| {
            job.set_action(move |cx| {
                let api = Arc::clone(&api);

                async move {
                    match rank_poll::poll(&api, &cx.db, Timestamp::now()).await {
                        Ok((outcome, events)) => {
                            debug!(?outcome, "deadlock: rank poll finished");

                            if !events.is_empty() {
                                announce_squad(cx, api, events).await;
                            }
                        },
                        Err(DeadlockError::Api(
                            e @ DeadlockApiError::Busy { .. },
                        )) => {
                            debug!(error = %e, "deadlock: rank poll deferred, deadlock-api is busy");
                        },
                        Err(e) if e.is_transient() => {
                            warn!(error = %e, "deadlock: rank poll deferred, deadlock-api unavailable");
                        },
                        Err(e) => error!(error = ?e, "deadlock: rank poll failed"),
                    }
                }
            })
        })
    }
}

async fn announce_squad(
    cx: CronCtx,
    api: Arc<DeadlockApi>,
    events: Vec<SquadEvent>,
) {
    match squad_deliver::deliver(&cx, &api, events).await {
        Ok(posts) => debug!(posts, "deadlock: squad events delivered"),
        Err(e) => error!(error = ?e, "deadlock: failed to deliver squad events"),
    }
}

pub struct DeadlockLeaderboardCron;

impl DeadlockLeaderboardCron {
    pub fn cron_job(api: Arc<DeadlockApi>) -> WorkerJobResult {
        WorkerJob::new("deadlock_leaderboard", "0 0 18 * * Sun *").map(|job| {
            job.set_action(move |cx| {
                let api = Arc::clone(&api);

                async move {
                    post_leaderboards(cx, api).await;
                }
            })
        })
    }
}

async fn post_leaderboards(cx: CronCtx, api: Arc<DeadlockApi>) {
    match squad_deliver::post_leaderboards(&cx, &api).await {
        Ok(posts) => debug!(posts, "deadlock: squad leaderboards posted"),
        Err(e) => error!(error = ?e, "deadlock: failed to post squad leaderboards"),
    }
}

pub struct DeadlockBriefingCron;

impl DeadlockBriefingCron {
    pub fn cron_job() -> WorkerJobResult {
        WorkerJob::new("deadlock_patch_briefing", "30 */10 * * * * *").map(|job| {
            job.set_action(move |cx| async move {
                brief(cx).await;
            })
        })
    }
}

async fn brief(cx: CronCtx) {
    match briefing::run(&cx, Timestamp::now()).await {
        Ok(outcome) if outcome == BriefingOutcome::default() => {
            debug!("deadlock: no patch briefings to send");
        },
        Ok(outcome) => info!(?outcome, "deadlock: patch briefings sent"),
        Err(e) => error!(error = ?e, "deadlock: patch briefing failed"),
    }
}

pub struct DeadlockCacheGcCron;

impl DeadlockCacheGcCron {
    pub fn cron_job() -> WorkerJobResult {
        WorkerJob::new("deadlock_cache_gc", "0 15 4 * * * *").map(|job| {
            job.set_action(|cx| async move {
                match gc::run(&cx.db, Timestamp::now()).await {
                    Ok(outcome) => info!(?outcome, "deadlock: cache gc finished"),
                    Err(e) => error!(error = ?e, "deadlock: cache gc failed"),
                }

                match ScheduledTasks::purge_unclaimed(
                    &cx.db,
                    &[tasks::LEADERBOARD],
                    PLATFORM_STALE_AFTER,
                )
                .await
                {
                    Ok(purged) => {
                        info!(purged, "deadlock: stale leaderboard tasks purged");
                    },
                    Err(e) => {
                        error!(error = ?e, "deadlock: leaderboard task gc failed");
                    },
                }
            })
        })
    }
}

async fn watch(api: &DeadlockApi, pool: &PgPool) {
    match patch_watch::run(api, pool, Timestamp::now()).await {
        Ok(outcome) if outcome == WatchOutcome::default() => {
            debug!("deadlock: patch watch found nothing new");
        },
        Ok(outcome) => info!(?outcome, "deadlock: patch watch made progress"),
        Err(DeadlockError::Api(e @ DeadlockApiError::Busy { .. })) => {
            debug!(error = %e, "deadlock: patch watch deferred, deadlock-api is busy");
        },
        Err(e) if e.is_transient() => {
            warn!(error = %e, "deadlock: patch watch deferred, deadlock-api unavailable");
        },
        Err(e) => error!(error = ?e, "deadlock: patch watch failed"),
    }
}
