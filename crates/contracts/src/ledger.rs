use async_trait::async_trait;
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_app::stats::{self, StatDef, StatQuery};
use zayden_core::paginate::{PAGE_SIZE, Window};
use zayden_core::{as_i64, as_u64};

use crate::board::MAX_PAGE;
use crate::{
    BoardDef,
    BoardGroup,
    BoardPage,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Place,
    Subject,
};

/// The stats behind one board; several stats add up to one number.
#[derive(Debug, Clone, Copy)]
pub struct BoardStats {
    pub value: &'static [StatDef],
    /// One list per name in `BoardDef::extra`, in the same order.
    pub extra: &'static [&'static [StatDef]],
}

/// Boards read from `stat_values`, so a module needs no ranking SQL of its own.
#[derive(Debug, Clone, Copy)]
pub struct LedgerBoards {
    pub group: &'static BoardGroup,
    pub boards: &'static [BoardDef],
    /// One per board, in the same order.
    pub stats: &'static [BoardStats],
}

impl LedgerBoards {
    fn find(&self, q: &BoardQuery) -> Result<&'static BoardStats, ContractError> {
        let supported = q.board.scopes.contains(&q.place.kind())
            && q.board.periods.contains(&q.period)
            && (q.start.is_none() || q.period != BoardPeriod::All)
            && !matches!(q.place, Place::Channel { .. });
        self.boards
            .iter()
            .zip(self.stats)
            .find(|(board, _)| supported && *board == q.board)
            .map(|(_, stats)| stats)
            .ok_or(ContractError::UnsupportedQuery(q.board.key))
    }
}

fn query<'a>(q: &BoardQuery, stats: &'a [StatDef]) -> StatQuery<'a> {
    StatQuery {
        slot: q.slot,
        guild: q.place.guild().map(|guild| as_i64(guild.get())),
        stats,
        period: q.period,
        start: q.start,
    }
}

#[async_trait]
impl BoardProvider for LedgerBoards {
    fn group(&self) -> &'static BoardGroup {
        self.group
    }

    fn boards(&self) -> &'static [BoardDef] {
        self.boards
    }

    async fn page(
        &self,
        pool: &PgPool,
        q: &BoardQuery,
    ) -> Result<BoardPage, ContractError> {
        let source = self.find(q)?;
        let window = Window::new(q.page.clamp(1, MAX_PAGE), PAGE_SIZE);
        let rows = stats::page(
            pool,
            &query(q, source.value),
            window.fetch_limit(),
            window.offset(),
        )
        .await?;
        let (rows, has_next) = window.split(rows);

        let users: Vec<i64> = rows.iter().map(|(user, _)| *user).collect();
        let mut entries: Vec<Entry> = rows
            .into_iter()
            .map(|(user, value)| Entry {
                subject: Subject::User(UserId::new(as_u64(user))),
                value,
                extra: Vec::new(),
                text: None,
                live: false,
            })
            .collect();
        for extra in source.extra {
            let values = stats::values(pool, &query(q, extra), &users).await?;
            for (entry, user) in entries.iter_mut().zip(&users) {
                let value = values
                    .iter()
                    .find(|(found, _)| found == user)
                    .map_or(0, |(_, value)| *value);
                entry.extra.push(value);
            }
        }
        Ok(BoardPage { entries, has_next })
    }

    async fn rank_of(
        &self,
        pool: &PgPool,
        q: &BoardQuery,
        user: UserId,
    ) -> Result<Option<u64>, ContractError> {
        let source = self.find(q)?;
        let rank =
            stats::rank(pool, &query(q, source.value), as_i64(user.get())).await?;
        Ok(rank.map(i64::unsigned_abs))
    }
}
