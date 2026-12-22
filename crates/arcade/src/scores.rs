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
    let points = points.max(1);
    let amount = i64::from(points);
    let (total, best) = game_stats(game);

    let mut tx = pool.begin().await?;
    ensure_guild(&mut *tx, guild_id).await?;
    sqlx::query!(
        "INSERT INTO arcade_scores (slot, guild_id, user_id, game, score, best)
        VALUES ($6, $1, $2, $3, $4, $5)
        ON CONFLICT (slot, guild_id, game, user_id) DO UPDATE SET
            score = arcade_scores.score + EXCLUDED.score,
            best = GREATEST(arcade_scores.best, EXCLUDED.best)",
        guild_id,
        user_id,
        game.as_str(),
        amount,
        points,
        slot.as_str()
    )
    .execute(&mut *tx)
    .await?;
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
