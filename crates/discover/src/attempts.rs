use std::borrow::Cow;
use std::slice;

use contracts::{Activity, ActivityEvent, Bump, Game, activity};
use jiff::Timestamp;
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::{PgConnection, PgExecutor, PgPool};
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_core::{Capabilities, as_i64};

use crate::board::CHESS;
use crate::error::Result;

pub const MAX_TRIES: i16 = 3;
pub const FIRST_POINTS: i64 = 3;
pub const LATER_POINTS: i64 = 1;

/// One member at one puzzle in one server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Solver<'a> {
    pub guild: GuildId,
    pub slot: Slot,
    pub user: UserId,
    pub puzzle: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub tries: i16,
    /// They looked at the solution in any server before solving the puzzle there.
    pub solution_seen: bool,
    pub solved: bool,
}

impl Progress {
    /// Why they can't answer any more, if they can't.
    #[must_use]
    pub const fn closed(self) -> Option<Outcome> {
        if self.solved {
            Some(Outcome::AlreadySolved)
        } else if self.tries >= MAX_TRIES {
            Some(Outcome::OutOfTries)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Solved { first: bool },
    SolvedAfterLooking,
    Wrong { left: i16 },
    AlreadySolved,
    OutOfTries,
}

impl Outcome {
    #[must_use]
    pub fn reply(self) -> Cow<'static, str> {
        match self {
            Self::Solved { first: true } => Cow::Owned(format!(
                "That's right, and you're the first here to solve it! +{FIRST_POINTS} points."
            )),
            Self::Solved { first: false } => {
                Cow::Owned(format!("That's right! +{LATER_POINTS} point."))
            },
            Self::SolvedAfterLooking => Cow::Borrowed(
                "That's right! You looked at the solution first, so it earns no points.",
            ),
            Self::Wrong { left: 0 } => {
                Cow::Borrowed("That's not it, and that was your last try.")
            },
            Self::Wrong { left: 1 } => {
                Cow::Borrowed("That's not it. You have 1 try left.")
            },
            Self::Wrong { left } => {
                Cow::Owned(format!("That's not it. You have {left} tries left."))
            },
            Self::AlreadySolved => {
                Cow::Borrowed("You already solved this puzzle here.")
            },
            Self::OutOfTries => {
                Cow::Borrowed("You've used all your tries on this puzzle.")
            },
        }
    }
}

impl Solver<'_> {
    const fn guild_id(&self) -> i64 {
        as_i64(self.guild.get())
    }

    const fn user_id(&self) -> i64 {
        as_i64(self.user.get())
    }

    /// Serialises right answers per (guild, slot, puzzle), so only one is the first.
    async fn lock(&self, conn: &mut PgConnection) -> sqlx::Result<()> {
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended('chess:' || $1::bigint::text || ':' || $2::text || ':' || $3::text, 0))",
            self.guild_id(),
            self.slot.as_str(),
            self.puzzle
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    pub async fn progress(
        &self,
        executor: impl PgExecutor<'_>,
    ) -> sqlx::Result<Progress> {
        sqlx::query_as!(
            Progress,
            r#"SELECT
                COALESCE(max(tries) FILTER (WHERE guild_id = $1), 0::smallint) AS "tries!",
                COALESCE(bool_or(solution_seen), FALSE) AS "solution_seen!",
                COALESCE(bool_or(solved_at IS NOT NULL) FILTER (WHERE guild_id = $1), FALSE) AS "solved!"
            FROM chess_attempts
            WHERE slot = $2 AND puzzle_id = $3 AND user_id = $4"#,
            self.guild_id(),
            self.slot.as_str(),
            self.puzzle,
            self.user_id()
        )
        .fetch_one(executor)
        .await
    }

    /// Call it before showing the solution. `true` when solving the puzzle here can
    /// no longer earn points; `false` when they had already solved it.
    pub async fn mark_seen(&self, pool: &PgPool) -> Result<bool> {
        ensure_guild(pool, self.guild_id()).await?;
        let seen = sqlx::query_scalar!(
            "INSERT INTO chess_attempts AS a
                (guild_id, slot, puzzle_id, user_id, solution_seen)
            VALUES ($1, $2, $3, $4, TRUE)
            ON CONFLICT (guild_id, slot, puzzle_id, user_id) DO UPDATE
            SET solution_seen = a.solved_at IS NULL
            RETURNING solution_seen",
            self.guild_id(),
            self.slot.as_str(),
            self.puzzle,
            self.user_id()
        )
        .fetch_one(pool)
        .await?;
        Ok(seen)
    }

    /// Counts an answer against the tries and pays a right one.
    pub async fn submit(
        &self,
        pool: &PgPool,
        caps: &Capabilities,
        channel: GenericChannelId,
        right: bool,
    ) -> Result<Outcome> {
        let mut tx = pool.begin().await?;
        ensure_guild(&mut *tx, self.guild_id()).await?;
        if right {
            self.lock(&mut tx).await?;
        }
        let Some((tries, solution_seen)) = self.use_try(&mut tx).await? else {
            let progress = self.progress(&mut *tx).await?;
            return Ok(progress.closed().unwrap_or(Outcome::OutOfTries));
        };

        let outcome = if !right {
            Outcome::Wrong { left: MAX_TRIES - tries }
        } else if solution_seen {
            Outcome::SolvedAfterLooking
        } else {
            let first = self.mark_solved(&mut tx).await?;
            let amount = if first { FIRST_POINTS } else { LATER_POINTS };
            let won = self.game_won(channel);
            activity::enqueue(&mut tx, slice::from_ref(&won)).await?;
            contracts::stats::record(
                &mut tx,
                caps,
                self.slot,
                Some(self.guild),
                &won.key,
                &[Bump { user: self.user_id(), stat: CHESS, amount }],
            )
            .await?;
            Outcome::Solved { first }
        };
        tx.commit().await?;
        Ok(outcome)
    }

    /// The tries used, this one included, and whether they looked at the solution.
    /// `None` when they have no try left or already solved it.
    async fn use_try(
        &self,
        conn: &mut PgConnection,
    ) -> sqlx::Result<Option<(i16, bool)>> {
        let row = sqlx::query!(
            r#"INSERT INTO chess_attempts AS a (guild_id, slot, puzzle_id, user_id, tries)
            VALUES ($1, $2, $3, $4, 1)
            ON CONFLICT (guild_id, slot, puzzle_id, user_id) DO UPDATE
            SET tries = a.tries + 1
            WHERE a.tries < $5 AND a.solved_at IS NULL
            RETURNING tries, solution_seen OR EXISTS (
                SELECT 1 FROM chess_attempts other
                WHERE other.slot = $2 AND other.puzzle_id = $3
                    AND other.user_id = $4 AND other.solution_seen
            ) AS "solution_seen!""#,
            self.guild_id(),
            self.slot.as_str(),
            self.puzzle,
            self.user_id(),
            MAX_TRIES
        )
        .fetch_optional(conn)
        .await?;
        Ok(row.map(|row| (row.tries, row.solution_seen)))
    }

    /// Whether nobody had solved it here before.
    async fn mark_solved(&self, conn: &mut PgConnection) -> sqlx::Result<bool> {
        let first = sqlx::query_scalar!(
            r#"SELECT NOT EXISTS (
                SELECT 1 FROM chess_attempts
                WHERE guild_id = $1 AND slot = $2 AND puzzle_id = $3
                    AND solved_at IS NOT NULL
            ) AS "first!""#,
            self.guild_id(),
            self.slot.as_str(),
            self.puzzle
        )
        .fetch_one(&mut *conn)
        .await?;
        sqlx::query!(
            "UPDATE chess_attempts SET solved_at = now()
            WHERE guild_id = $1 AND slot = $2 AND puzzle_id = $3 AND user_id = $4",
            self.guild_id(),
            self.slot.as_str(),
            self.puzzle,
            self.user_id()
        )
        .execute(conn)
        .await?;
        Ok(first)
    }

    #[must_use]
    pub fn game_won(&self, channel: GenericChannelId) -> ActivityEvent {
        ActivityEvent {
            guild: self.guild,
            slot: self.slot,
            user: self.user,
            at: Timestamp::now(),
            key: format!("chess:{}", self.puzzle),
            channel: Some(channel),
            announce: true,
            kind: Activity::GameWon(Game::Chess),
        }
    }
}
