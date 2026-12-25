use std::slice;

use contracts::{ActivityEvent, Bump, activity};
use sqlx::PgPool;
use zayden_app::parents::ensure_guild;
use zayden_core::{Capabilities, as_i64};

use crate::board::game_stats;
use crate::error::Result;
use crate::game::Game;

/// Pays the winner `won` names, and queues the event.
pub async fn award(
    pool: &PgPool,
    caps: &Capabilities,
    won: &ActivityEvent,
    game: Game,
    points: i32,
) -> Result<()> {
    let amount = i64::from(points.max(1));
    let user = as_i64(won.user.get());
    let (total, best) = game_stats(game);

    let mut tx = pool.begin().await?;
    ensure_guild(&mut *tx, as_i64(won.guild.get())).await?;
    activity::enqueue(&mut tx, slice::from_ref(won)).await?;
    contracts::stats::record(&mut tx, caps, won.slot, Some(won.guild), &won.key, &[
        Bump { user, stat: total, amount },
        Bump { user, stat: best, amount },
    ])
    .await?;
    tx.commit().await?;
    Ok(())
}
