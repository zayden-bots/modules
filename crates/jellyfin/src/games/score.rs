use std::slice;

use contracts::{ActivityEvent, Bump, activity};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_core::{Capabilities, as_i64};

use crate::board::game_stats;
use crate::error::{JellyfinError, Result};

pub const POINTS_CORRECT: i32 = 10;

/// One settled answer.
#[derive(Debug, Clone, Copy)]
pub struct Play<'a> {
    pub slot: Slot,
    pub guild: GuildId,
    pub user: UserId,
    pub game: &'a str,
    pub correct: bool,
    /// Names this guess: a round takes several, each counted as played.
    pub key: &'a str,
}

pub struct ScoreRow;

impl ScoreRow {
    pub async fn record(
        pool: &PgPool,
        caps: &Capabilities,
        play: Play<'_>,
        won: Option<&ActivityEvent>,
    ) -> Result<()> {
        let stats = game_stats(play.game).ok_or_else(|| {
            JellyfinError::Internal(format!("unknown game `{}`", play.game))
        })?;
        let discord_id = as_i64(play.user.get());
        let points = if play.correct { i64::from(POINTS_CORRECT) } else { 0 };

        let mut tx = pool.begin().await?;

        ensure_guild(&mut *tx, as_i64(play.guild.get())).await?;

        if let Some(won) = won {
            activity::enqueue(&mut tx, slice::from_ref(won)).await?;
        }
        let bump = |stat, amount| Bump { user: discord_id, stat, amount };
        contracts::stats::record(
            &mut tx,
            caps,
            play.slot,
            Some(play.guild),
            play.key,
            &[
                bump(stats.points, points),
                bump(stats.correct, i64::from(play.correct)),
                bump(stats.played, 1),
            ],
        )
        .await?;

        tx.commit().await?;
        Ok(())
    }
}
