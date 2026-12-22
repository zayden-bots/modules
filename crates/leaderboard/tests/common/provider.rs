use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use contracts::{
    BoardDef,
    BoardGroup,
    BoardPage,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Subject,
};
use jiff::civil::Date;
use serenity::all::UserId;
use sqlx::PgPool;
use tokio::sync::Barrier;
use zayden_core::paginate::PAGE_SIZE;

use crate::defs::BASE;

static GROUP: BoardGroup =
    BoardGroup { name: "fake", description: "Fake scores.", option: "board" };
static BOARDS: [BoardDef; 1] = [BASE];

type Period = (BoardPeriod, Option<Date>);

pub(crate) const fn entry(user: u64, value: i64) -> Entry {
    Entry {
        subject: Subject::User(UserId::new(user)),
        value,
        extra: Vec::new(),
        text: None,
        live: false,
    }
}

/// Entries from memory, in rank order, per period and `start`.
#[derive(Default)]
pub(crate) struct Fake {
    pub entries: Mutex<HashMap<Period, Vec<Entry>>>,
    /// `(start, page)` of every page read.
    pub asked: Mutex<Vec<(Option<Date>, u32)>>,
    /// Holds each read until as many reads as the barrier takes have arrived.
    pub barrier: Option<Barrier>,
}

impl Fake {
    pub(crate) fn set(
        &self,
        period: BoardPeriod,
        start: Option<Date>,
        entries: Vec<Entry>,
    ) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((period, start), entries);
    }
}

#[async_trait]
impl BoardProvider for Fake {
    fn group(&self) -> &'static BoardGroup {
        &GROUP
    }

    fn boards(&self) -> &'static [BoardDef] {
        &BOARDS
    }

    async fn page(
        &self,
        _pool: &PgPool,
        q: &BoardQuery,
    ) -> Result<BoardPage, ContractError> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((q.start, q.page));
        if let Some(barrier) = &self.barrier {
            barrier.wait().await;
        }
        let all = self
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(q.period, q.start))
            .cloned()
            .unwrap_or_default();
        let size = PAGE_SIZE as usize;
        let skip = (q.page.saturating_sub(1) as usize) * size;
        Ok(BoardPage {
            has_next: all.len() > skip + size,
            entries: all.into_iter().skip(skip).take(size).collect(),
        })
    }

    async fn rank_of(
        &self,
        _pool: &PgPool,
        _q: &BoardQuery,
        _user: UserId,
    ) -> Result<Option<u64>, ContractError> {
        Ok(None)
    }
}
