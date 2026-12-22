use contracts::Bump;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::parents::{ensure_guild, ensure_user};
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
    pub username: &'a str,
    pub game: &'a str,
    pub correct: bool,
}

pub struct ScoreRow;

impl ScoreRow {
    pub async fn record(
        pool: &PgPool,
        caps: &Capabilities,
        play: Play<'_>,
    ) -> Result<()> {
        let stats = game_stats(play.game).ok_or_else(|| {
            JellyfinError::Internal(format!("unknown game `{}`", play.game))
        })?;
        let guild = as_i64(play.guild.get());
        let discord_id = as_i64(play.user.get());
        let points = if play.correct { POINTS_CORRECT } else { 0 };
        let hit = i32::from(play.correct);

        let mut tx = pool.begin().await?;

        ensure_guild(&mut *tx, guild).await?;

        ensure_user(&mut *tx, discord_id, play.username).await?;

        sqlx::query!(
            r#"
            INSERT INTO jellyfin_game_scores
                (slot, guild_id, user_id, game, points, correct, played, last_played_at)
            VALUES ($6, $1, $2, $3, $4, $5, 1, now())
            ON CONFLICT (slot, guild_id, user_id, game) DO UPDATE SET
                points = jellyfin_game_scores.points + EXCLUDED.points,
                correct = jellyfin_game_scores.correct + EXCLUDED.correct,
                played = jellyfin_game_scores.played + 1,
                last_played_at = now()
            "#,
            guild,
            discord_id,
            play.game,
            points,
            hit,
            play.slot.as_str(),
        )
        .execute(&mut *tx)
        .await?;

        let bump = |stat, amount| Bump { user: discord_id, stat, amount };
        contracts::stats::record(&mut tx, caps, play.slot, Some(play.guild), &[
            bump(stats.points, i64::from(points)),
            bump(stats.correct, i64::from(hit)),
            bump(stats.played, 1),
        ])
        .await?;

        tx.commit().await?;
        Ok(())
    }
}
