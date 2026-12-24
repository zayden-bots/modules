use std::sync::Arc;

use contracts::{ClosedPeriod, PeriodClose, Results};
use jiff::Timestamp;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use tracing::error;
use zayden_app::applications::Slot;
use zayden_app::claim;
use zayden_core::{Capabilities, Scope, as_i64, as_u64};

use crate::announce::{self, Announcement, Line, period_name};
use crate::error::Result;
use crate::posts;
use crate::results::{self, Contest};

/// Settles every payout that is due. One that fails is tried again on the next
/// tick and does not hold up the others.
pub async fn run(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    bot: UserId,
    now: Timestamp,
) {
    for (_, payout) in caps.offered::<dyn PeriodClose>() {
        if let Err(error) = settle(pool, caps, &payout, slot, bot, now).await {
            error!(?error, payout = payout.key(), "payout failed");
        }
    }
}

async fn settle(
    pool: &PgPool,
    caps: &Capabilities,
    payout: &Arc<dyn PeriodClose>,
    slot: Slot,
    bot: UserId,
    now: Timestamp,
) -> Result<()> {
    let (key, period) = (payout.key(), payout.period());
    let rule = format!("{key}:{}", slot.as_str());
    let mut conn = pool.acquire().await?;
    let starts = claim::unclaimed(&mut conn, &rule, period, now).await?;
    drop(conn);
    let Some(last) = starts.last().copied() else {
        return Ok(());
    };
    let audience = audience(pool, caps, slot, key).await?;

    for start in starts {
        let mut tx = pool.begin().await?;
        if !claim::claim(&mut tx, &rule, start).await? {
            continue;
        }
        let closed =
            ClosedPeriod { slot, period, start, latest: start == last, bot };
        if let Some(won) = payout.close(&mut tx, &closed).await? {
            let contest = Contest {
                rule: &rule,
                start,
                guild: None,
                slot,
                board: key,
                period,
            };
            let values =
                won.lines.iter().map(|line| (as_i64(line.user.get()), line.value));
            results::store(&mut tx, contest, values).await?;

            if closed.latest {
                for (guild, channel) in &audience {
                    let post = announcement(*guild, *channel, &closed, &won);
                    let task = announce::key(*guild, key, start);
                    announce::queue(&mut tx, slot, task, &post, now).await?;
                }
            }
        }
        tx.commit().await?;
    }
    Ok(())
}

/// Guilds that want to hear about the payout and have its module on.
async fn audience(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    key: &str,
) -> Result<Vec<(i64, i64)>> {
    let mut audience = Vec::new();
    for (guild, channel) in posts::audience(pool, slot, key).await? {
        let scope = Scope::new(Some(GuildId::new(as_u64(guild))), slot);
        let enabled = caps.all::<dyn PeriodClose>(scope).await;
        if enabled.iter().any(|(_, payout)| payout.key() == key) {
            audience.push((guild, channel));
        }
    }
    Ok(audience)
}

fn announcement(
    guild: i64,
    channel: i64,
    closed: &ClosedPeriod,
    won: &Results,
) -> Announcement {
    Announcement {
        guild,
        channel,
        title: won.title.clone(),
        above: None,
        lines: won
            .lines
            .iter()
            .map(|line| Line {
                user: as_i64(line.user.get()),
                text: line.text.clone(),
            })
            .collect(),
        below: won.note.clone(),
        role: None,
        footer: period_name(closed.period, closed.start),
        by_name: true,
        attempt: 0,
    }
}
