use async_trait::async_trait;
use contracts::board::MAX_PAGE;
use contracts::{
    BoardDef,
    BoardGroup,
    BoardPage,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Place,
    ScopeKind,
    Subject,
    Unit,
};
use jiff::Timestamp;
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_core::{as_i64, as_u64};

use crate::error::PartyError;
use crate::trivia::{Period, leaderboard};

static GROUP: BoardGroup = BoardGroup {
    name: "trivia",
    description: "Who knows the most.",
    option: "board",
};

const TRIVIA: BoardDef = BoardDef {
    key: "party.trivia",
    choice: "trivia",
    label: "Trivia",
    emoji: "🧠",
    value_label: "Correct answers",
    prefix: "",
    unit: Unit::Text("pts"),
    extra: &[],
    scopes: &[ScopeKind::Server],
    periods: &[BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month],
    note: None,
    empty: "No points yet.",
    ranks_users: true,
};

static BOARDS: [BoardDef; 1] = [TRIVIA];

/// The guild to filter by, and when the period started.
fn target(q: &BoardQuery) -> Result<(i64, Option<Timestamp>), ContractError> {
    let unsupported = ContractError::UnsupportedQuery(q.board.key);
    if q.board.key != TRIVIA.key {
        return Err(unsupported);
    }
    let Place::Server(guild) = q.place else {
        return Err(unsupported);
    };
    let period = match q.period {
        BoardPeriod::All => Period::All,
        BoardPeriod::Week => Period::Week,
        BoardPeriod::Month => Period::Month,
    };
    Ok((as_i64(guild.get()), period.current_start(Timestamp::now())))
}

fn contract_error(error: PartyError) -> ContractError {
    if let PartyError::Database(error) = error {
        ContractError::Db(error)
    } else {
        ContractError::Other(Box::new(error))
    }
}

pub struct PartyBoards;

#[async_trait]
impl BoardProvider for PartyBoards {
    fn group(&self) -> &'static BoardGroup {
        &GROUP
    }

    fn boards(&self) -> &'static [BoardDef] {
        &BOARDS
    }

    async fn page(
        &self,
        pool: &PgPool,
        q: &BoardQuery,
    ) -> Result<BoardPage, ContractError> {
        let (guild, since) = target(q)?;
        let index = q.page.clamp(1, MAX_PAGE) - 1;
        let page = leaderboard::page(pool, guild, q.slot, since, None, index)
            .await
            .map_err(contract_error)?;
        let entries = page
            .entries
            .into_iter()
            .map(|entry| Entry {
                subject: Subject::User(UserId::new(as_u64(entry.user_id))),
                value: entry.points,
                extra: Vec::new(),
                live: false,
            })
            .collect();
        Ok(BoardPage { entries, has_next: page.has_next })
    }

    async fn rank_of(
        &self,
        pool: &PgPool,
        q: &BoardQuery,
        user: UserId,
    ) -> Result<Option<u64>, ContractError> {
        let (guild, since) = target(q)?;
        let rank = leaderboard::rank(pool, guild, q.slot, since, as_i64(user.get()))
            .await
            .map_err(contract_error)?;
        Ok(rank.map(i64::unsigned_abs))
    }
}
