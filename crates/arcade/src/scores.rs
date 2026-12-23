use contracts::Bump;
use serenity::all::GuildId;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_core::{Capabilities, as_u64};

use crate::board::game_stats;
use crate::error::Result;
use crate::game::Game;

pub async fn award(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    guild_id: i64,
    user_id: i64,
    game: Game,
    points: i32,
) -> Result<()> {
    let amount = i64::from(points.max(1));
    let (total, best) = game_stats(game);

    let mut tx = pool.begin().await?;
    ensure_guild(&mut *tx, guild_id).await?;
    contracts::stats::record(
        &mut tx,
        caps,
        slot,
        Some(GuildId::new(as_u64(guild_id))),
        &[Bump { user: user_id, stat: total, amount }, Bump {
            user: user_id,
            stat: best,
            amount,
        }],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
