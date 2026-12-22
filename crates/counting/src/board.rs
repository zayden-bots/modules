use std::sync::Arc;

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
    Place,
    ScopeKind,
    Subject,
    Unit,
};
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_core::{as_i64, as_u64};

use crate::leaderboard::{Board, Period, Scope};
use crate::state::CountingState;
use crate::{global, leaderboard};

const MONTHLY: &[BoardPeriod] = &[BoardPeriod::All, BoardPeriod::Month];

static GROUP: BoardGroup = BoardGroup {
    name: "counting",
    description: "Counting records.",
    option: "board",
};

static BOARDS: [BoardDef; 4] = [
    board("counting.users", Board::Users, "🔢", "Counts", MONTHLY),
    board("counting.current", Board::Current, "▶️", "Count", &[
        BoardPeriod::All,
    ]),
    board("counting.high", Board::High, "🏆", "Count", MONTHLY),
    board("counting.total", Board::Total, "🧮", "Counts", MONTHLY),
];

const fn board(
    key: &'static str,
    board: Board,
    emoji: &'static str,
    value_label: &'static str,
    periods: &'static [BoardPeriod],
) -> BoardDef {
    BoardDef {
        key,
        choice: board.as_str(),
        label: board.label(),
        emoji,
        value_label,
        prefix: "",
        unit: Unit::None,
        extra: &[],
        scopes: &[ScopeKind::Server, ScopeKind::Channel, ScopeKind::Global],
        periods,
        note: Some("Solo and no-fail runs are not ranked"),
        empty: "No counts yet.",
        ranks_users: matches!(board, Board::Users),
    }
}

/// Closed months are kept per member and per channel of one server.
fn closed_month_served(board: Board, period: Period, place: Place) -> bool {
    matches!(board, Board::Users | Board::Total)
        && period == Period::Month
        && place != Place::Global
}

fn target(q: &BoardQuery) -> Result<(Board, Period), ContractError> {
    let served = BOARDS.contains(q.board) && q.board.periods.contains(&q.period);
    let period = match q.period {
        BoardPeriod::All => Some(Period::All),
        BoardPeriod::Month => Some(Period::Month),
        BoardPeriod::Week => None,
    };
    Board::parse(q.board.choice)
        .zip(period)
        .filter(|&(board, period)| {
            served
                && (q.start.is_none() || closed_month_served(board, period, q.place))
        })
        .ok_or(ContractError::UnsupportedQuery(q.board.key))
}

/// `None` for the global scope.
fn local_scope(place: Place) -> Option<Scope> {
    let guild_id = as_i64(place.guild()?.get());
    let channel_id = if let Place::Channel { channel, .. } = place {
        Some(as_i64(channel.get()))
    } else {
        None
    };
    Some(Scope { guild_id, channel_id })
}

pub struct CountingBoards {
    state: Arc<CountingState>,
}

impl CountingBoards {
    #[must_use]
    pub const fn new(state: Arc<CountingState>) -> Self {
        Self { state }
    }
}

#[async_trait]
impl BoardProvider for CountingBoards {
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
        let (board, period) = target(q)?;
        let user = |id| Subject::User(UserId::new(as_u64(id)));

        if let Some(scope) = local_scope(q.place) {
            let page =
                leaderboard::page(pool, board, scope, period, q.start, q.page)
                    .await?;
            let entries = page
                .rows
                .into_iter()
                .map(|row| Entry {
                    subject: if board == Board::Users {
                        user(row.id)
                    } else {
                        Subject::Channel(GenericChannelId::new(as_u64(row.id)))
                    },
                    value: row.value,
                    extra: Vec::new(),
                    text: None,
                    live: row.live,
                })
                .collect();
            return Ok(BoardPage { entries, has_next: page.has_next });
        }

        let page =
            global::listed_page(&self.state, pool, q.slot, board, period, q.page)
                .await?;
        let entries = page
            .rows
            .into_iter()
            .map(|row| Entry {
                subject: if board == Board::Users {
                    user(row.id)
                } else {
                    Subject::Guild(GuildId::new(as_u64(row.guild_id)))
                },
                value: row.value,
                extra: Vec::new(),
                text: None,
                live: row.live,
            })
            .collect();
        Ok(BoardPage { entries, has_next: page.has_next })
    }

    /// Always live, so a global rank can be ahead of a cached page.
    async fn rank_of(
        &self,
        pool: &PgPool,
        q: &BoardQuery,
        user: UserId,
    ) -> Result<Option<u64>, ContractError> {
        let (Board::Users, period) = target(q)? else {
            return Err(ContractError::UnsupportedQuery(q.board.key));
        };
        let user = as_i64(user.get());
        let rank = match local_scope(q.place) {
            Some(scope) => {
                leaderboard::user_rank(pool, scope, period, q.start, user).await?
            },
            None => global::user_rank(pool, q.slot, period, user).await?,
        };
        Ok(rank.map(i64::unsigned_abs))
    }
}
