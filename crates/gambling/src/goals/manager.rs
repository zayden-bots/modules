use jiff::civil::Date;
use jiff_sqlx::ToSqlx;
use serenity::all::{GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, as_i64};

use super::{Draw, GOAL_REGISTRY};
use crate::events::Event;
use crate::{GamblingGoalsRow, GamblingManager, GameRow, Result};

pub(crate) const GOAL_COINS: i64 = 5_000;
pub(crate) const SET_GEMS: i64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalNotice {
    pub id: String,
    pub title: String,
}

/// What one event did to a member's goals, and what they were paid for it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Advance {
    pub completed: Vec<GoalNotice>,
    /// The event completed the last goal of the day.
    pub all_done: bool,
    pub coins: i64,
    pub gems: i64,
}

/// Goal progress that is worked out but not written yet.
#[derive(Default)]
pub(crate) struct Pending {
    /// Whether today's set was drawn just now.
    pub drawn: bool,
    ids: Vec<i32>,
    progress: Vec<i64>,
    completed: Vec<GoalNotice>,
    all_done: bool,
}

impl Pending {
    fn apply(rows: &mut [GamblingGoalsRow], event: &Event, drawn: bool) -> Self {
        let mut pending = Self { drawn, ..Self::default() };

        for row in rows.iter_mut().filter(|row| !row.is_complete()) {
            let Some(goal) = GOAL_REGISTRY.get_definition(&row.goal_id) else {
                continue;
            };

            let before = row.progress;
            (goal.update_fn)(row, event);
            if row.progress == before {
                continue;
            }

            pending.ids.push(row.id);
            pending.progress.push(row.progress);
            if row.is_complete() {
                pending.completed.push(GoalNotice {
                    id: row.goal_id.clone(),
                    title: row.title(),
                });
            }
        }

        pending.all_done = !pending.completed.is_empty()
            && rows.iter().all(GamblingGoalsRow::is_complete);
        pending
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub(crate) async fn settle(
        self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
    ) -> Result<Advance> {
        if !self.is_empty() {
            sqlx::query!(
                "UPDATE gambling_goals g SET progress = u.progress
                FROM UNNEST($1::int[], $2::bigint[]) AS u (id, progress)
                WHERE g.id = u.id",
                &self.ids,
                &self.progress
            )
            .execute(&mut *conn)
            .await?;
        }

        let coins = self.completed.iter().map(|_| GOAL_COINS).sum();
        if coins > 0 {
            GamblingManager::add_coins(&mut *conn, slot, user, coins).await?;
        }
        let gems = if self.all_done { SET_GEMS } else { 0 };
        if gems > 0 {
            GamblingManager::add_gems(conn, slot, user, gems).await?;
        }

        Ok(Advance {
            completed: self.completed,
            all_done: self.all_done,
            coins,
            gems,
        })
    }
}

pub struct GoalsManager;

impl GoalsManager {
    /// Until the transaction ends, nobody else can draw or move this member's goals.
    /// Take it before any lock on their `gambling` row.
    pub async fn lock(
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
    ) -> sqlx::Result<()> {
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended('goals:' || $1::text || ':' || $2::bigint::text, 0))",
            slot.as_str(),
            as_i64(user.get())
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    #[expect(
        trivial_casts,
        reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
    )]
    pub(super) async fn is_drawn(
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        day: Date,
    ) -> sqlx::Result<bool> {
        sqlx::query_scalar!(
            r#"SELECT EXISTS (
                SELECT 1 FROM gambling_goals
                WHERE slot = $1 AND user_id = $2 AND day >= $3
            ) AS "drawn!""#,
            slot.as_str(),
            as_i64(user.get()),
            day.to_sqlx() as jiff_sqlx::Date
        )
        .fetch_one(conn)
        .await
    }

    #[expect(
        trivial_casts,
        reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
    )]
    async fn rows(
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        day: Date,
    ) -> sqlx::Result<Vec<GamblingGoalsRow>> {
        sqlx::query_as!(
            GamblingGoalsRow,
            "SELECT id, goal_id, progress, target FROM gambling_goals
            WHERE slot = $1 AND user_id = $2 AND day >= $3
            ORDER BY id
            FOR UPDATE",
            slot.as_str(),
            as_i64(user.get()),
            day.to_sqlx() as jiff_sqlx::Date
        )
        .fetch_all(conn)
        .await
    }

    /// Replaces the sets of earlier days with a new one.
    #[expect(
        trivial_casts,
        reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
    )]
    async fn draw(
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        draw: &Draw,
    ) -> sqlx::Result<Vec<GamblingGoalsRow>> {
        let (ids, targets): (Vec<_>, Vec<_>) = GOAL_REGISTRY
            .select_daily_goal(&draw.available)
            .into_iter()
            .map(|goal| (goal.id.to_owned(), (goal.target)(draw)))
            .unzip();

        sqlx::query!(
            "DELETE FROM gambling_goals WHERE slot = $1 AND user_id = $2",
            slot.as_str(),
            as_i64(user.get())
        )
        .execute(&mut *conn)
        .await?;

        sqlx::query_as!(
            GamblingGoalsRow,
            "INSERT INTO gambling_goals (slot, user_id, day, goal_id, target)
            SELECT $1, $2, $3, g.goal_id, g.target
            FROM UNNEST($4::text[], $5::bigint[]) AS g (goal_id, target)
            RETURNING id, goal_id, progress, target",
            slot.as_str(),
            as_i64(user.get()),
            draw.day.to_sqlx() as jiff_sqlx::Date,
            &ids,
            &targets
        )
        .fetch_all(conn)
        .await
    }

    /// Today's goals, and whether they were drawn just now.
    async fn current(
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        draw: &Draw,
    ) -> sqlx::Result<(Vec<GamblingGoalsRow>, bool)> {
        let rows = Self::rows(&mut *conn, slot, user, draw.day).await?;
        if !rows.is_empty() {
            return Ok((rows, false));
        }
        Ok((Self::draw(conn, slot, user, draw).await?, true))
    }

    /// The goals to show a member, drawn first if they have none for today.
    pub async fn today(
        pool: &PgPool,
        caps: &Capabilities,
        slot: Slot,
        guild: Option<GuildId>,
        user: UserId,
    ) -> Result<Vec<GamblingGoalsRow>> {
        let mut tx = pool.begin().await?;

        Self::lock(&mut tx, slot, user).await?;
        // Goals refer to the wallet row, which a new member doesn't have yet.
        GameRow::insert_missing(&mut tx, slot, as_i64(user.get())).await?;
        let draw = Draw::load(&mut tx, caps, slot, guild, user).await?;
        let (rows, _) = Self::current(&mut tx, slot, user, &draw).await?;

        tx.commit().await?;
        Ok(rows)
    }

    /// Works out what the event does to today's goals. A new set is the only thing
    /// written.
    pub(crate) async fn prepare(
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        event: &Event,
        draw: &Draw,
    ) -> Result<Pending> {
        Self::lock(&mut *conn, slot, user).await?;
        let (mut rows, drawn) = Self::current(conn, slot, user, draw).await?;
        Ok(Pending::apply(&mut rows, event, drawn))
    }

    /// Moves today's goals and pays the ones the event completes, in the caller's
    /// transaction. The caller holds no lock on the member's `gambling` row.
    pub async fn advance(
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        event: &Event,
        draw: &Draw,
    ) -> Result<Advance> {
        Self::prepare(&mut *conn, slot, user, event, draw)
            .await?
            .settle(conn, slot, user)
            .await
    }
}
