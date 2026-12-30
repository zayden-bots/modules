use jiff::{SignedDuration, Timestamp};
use serenity::all::{Context, GuildId, Http, ThreadId, UserId};
use sqlx::PgPool;
use tracing::{error, info, warn};
use zayden_app::reputation::Member;
use zayden_core::mod_log::Entry;
use zayden_core::{
    CronCtx,
    CronJob,
    CronResult,
    HandlerError,
    Identity,
    WorkerJob,
    WorkerJobResult,
    WorkerModule,
    as_i64,
    as_u64,
    is_transient,
    serenity_to_jiff,
};

use crate::ID;
use crate::forum::is_gone;
use crate::log::{self, MarketEntry};
use crate::store::{self, CloseReason, Enforced, STUCK};
use crate::tasks::queue_renewals;

/// A thread that is older may be an old post whose row is gone.
const ORPHAN_FOR: SignedDuration = SignedDuration::from_hours(24);

pub struct MarketWorker;

impl WorkerModule for MarketWorker {
    fn id(&self) -> &'static str {
        ID
    }

    fn jobs(&self) -> Vec<WorkerJobResult> {
        vec![
            WorkerJob::new("market_upkeep", "0 */10 * * * * *").map(|job| {
                job.set_action(|cx: CronCtx| async move { upkeep(&cx.db).await })
            }),
            WorkerJob::new("market_purge", "0 40 4 * * * *").map(|job| {
                job.set_action(|cx: CronCtx| async move {
                    match store::purge(&cx.db).await {
                        Ok(0) => {},
                        Ok(posts) => info!(posts, "old market posts deleted"),
                        Err(error) => error!(?error, "old market posts not deleted"),
                    }
                })
            }),
        ]
    }
}

pub(crate) fn job(me: Identity) -> CronResult {
    CronJob::new("market_stuck", "30 */5 * * * * *").map(|job| {
        job.set_action(move |ctx: Context, pool: PgPool| async move {
            if let Err(error) = clear_stuck(&ctx.http, &pool, me).await {
                error!(?error, "stuck market posts not cleared");
            }
        })
    })
}

pub async fn upkeep(pool: &PgPool) {
    // Before the others, which would act on what these put off.
    if let Err(error) = store::hold(pool).await {
        error!(?error, "market trades not put off");
    }
    if let Err(error) = store::hold_posts(pool).await {
        error!(?error, "market posts not put off");
    }
    if let Err(error) = remind(pool).await {
        error!(?error, "market reminders not queued");
    }
    if let Err(error) = lapse(pool).await {
        error!(?error, "market trades not lapsed");
    }
    if let Err(error) = enforce_all(pool).await {
        error!(?error, "blocks in the market not applied");
    }
    if let Err(error) = renewals(pool).await {
        error!(?error, "renewals of market posts not queued");
    }
}

async fn renewals(pool: &PgPool) -> sqlx::Result<()> {
    let due = store::due(pool).await?;
    let mut conn = pool.acquire().await?;
    for posts in due.chunk_by(|a, b| (a.guild, a.slot) == (b.guild, b.slot)) {
        if let Some(first) = posts.first() {
            queue_renewals(&mut conn, first.guild, first.slot, posts).await?;
        }
    }
    Ok(())
}

async fn remind(pool: &PgPool) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    store::remind(&mut tx).await?;
    tx.commit().await
}

async fn lapse(pool: &PgPool) -> sqlx::Result<()> {
    for id in store::overdue(pool).await? {
        let mut tx = pool.begin().await?;
        let Some(trade) = store::lapse(&mut tx, id).await? else {
            continue;
        };
        let mut entry = Entry::new("Trade lapsed, nobody answered").trade(&trade);
        if let Some(listing) = store::get(&mut *tx, trade.listing).await? {
            entry = entry.listing(&listing);
        }
        let key = format!("lapsed:{id}");
        log::write(&mut tx, trade.guild, trade.slot, &key, &entry).await?;
        tx.commit().await?;
    }
    Ok(())
}

async fn enforce_all(pool: &PgPool) -> sqlx::Result<()> {
    for member in store::restricted(pool).await? {
        let mut tx = pool.begin().await?;
        enforce(&mut tx, member).await?;
        tx.commit().await?;
    }
    Ok(())
}

pub(crate) async fn enforce(
    conn: &mut sqlx::PgConnection,
    member: Member,
) -> sqlx::Result<Enforced> {
    let enforced = store::enforce(&mut *conn, member).await?;
    for listing in &enforced.closed {
        log::closed(&mut *conn, listing, CloseReason::Moderator).await?;
    }
    for trade in &enforced.voided {
        let entry =
            Entry::new("Trade cancelled, one of them is blocked").trade(trade);
        let key = format!("void:{}", trade.id);
        log::write(&mut *conn, member.guild, member.slot, &key, &entry).await?;
    }
    Ok(enforced)
}

async fn clear_stuck(
    http: &Http,
    pool: &PgPool,
    me: Identity,
) -> Result<(), HandlerError> {
    for id in store::stuck(pool, me.application_i64()).await? {
        // The thread goes first: until then the row says there is something to do.
        let Some(listing) = store::get(pool, id).await? else {
            continue;
        };
        if listing.application == me.application_i64() {
            let guild = GuildId::new(as_u64(listing.guild));
            match remove_orphans(http, pool, me, guild).await {
                Ok(true) => {},
                Ok(false) => continue,
                Err(error) => {
                    warn!(
                        ?error,
                        listing = id,
                        "forum not searched for a stuck post"
                    );
                    continue;
                },
            }
        }
        let mut tx = pool.begin().await?;
        store::abandon(&mut tx, id).await?;
        tx.commit().await?;
        info!(listing = id, "stuck market post cleared");
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfinished {
    No,
    /// Young enough that the bot may still be working on it.
    Maybe,
    Yes,
}

#[must_use]
pub fn unfinished(
    thread: ThreadId,
    owner: UserId,
    bot: UserId,
    known: &[i64],
    now: Timestamp,
) -> Unfinished {
    let age = serenity_to_jiff(&thread.created_at())
        .map_or(SignedDuration::ZERO, |at| now.duration_since(at));
    if owner != bot || age >= ORPHAN_FOR || known.contains(&as_i64(thread.get())) {
        Unfinished::No
    } else if age > STUCK {
        Unfinished::Yes
    } else {
        Unfinished::Maybe
    }
}

async fn remove_orphans(
    http: &Http,
    pool: &PgPool,
    me: Identity,
    guild: GuildId,
) -> Result<bool, HandlerError> {
    let guild_id = as_i64(guild.get());
    let Some(forum) = store::forum(pool, guild_id).await? else {
        return Ok(true);
    };
    let active = match guild.get_active_threads(http).await {
        Ok(active) => active,
        Err(error) if is_transient(&error) => return Err(error.into()),
        Err(error) => {
            warn!(?error, guild = guild_id, "no access to the market forum");
            return Ok(true);
        },
    };
    // Read after Discord's list, so a post finished meanwhile is known.
    let known = store::threads(pool, guild_id, me.slot).await?;
    let now = Timestamp::now();
    let mut sure = true;
    for thread in active.threads {
        if as_i64(thread.parent_id.get()) != forum {
            continue;
        }
        match unfinished(thread.id, thread.owner_id, me.user_id, &known, now) {
            Unfinished::No => continue,
            Unfinished::Maybe => {
                sure = false;
                continue;
            },
            Unfinished::Yes => {},
        }
        let deleted =
            thread.id.widen().delete(http, Some("Post was never finished")).await;
        match deleted {
            Ok(_) => info!(thread = %thread.id, "unfinished market post removed"),
            Err(error) if is_gone(&error) => {},
            Err(error) if is_transient(&error) => return Err(error.into()),
            // Trying again can't help, and the others wait for this.
            Err(error) => {
                warn!(?error, thread = %thread.id, "unfinished market post stays");
            },
        }
    }
    Ok(sure)
}
