use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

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
use deadlock_api::model::Rank;
use deadlock_api::rank::{Badge, badge_label};
use serenity::all::UserId;
use sqlx::PgPool;
use tokio::time::timeout;
use zayden_core::paginate::{PAGE_SIZE, Window};
use zayden_core::{as_i64, as_u64};

use crate::client::DeadlockApi;
use crate::db::players;
use crate::squad::{LeaderboardEntry, order_leaderboard};
use crate::squad_deliver::rank_names;

const RANKS_TIMEOUT: Duration = Duration::from_secs(5);

pub static GROUP: BoardGroup = BoardGroup {
    name: "deadlock",
    description: "Deadlock squad ranks.",
    option: "board",
};

pub static BOARDS: [BoardDef; 1] = [BoardDef {
    key: "deadlock.squad",
    choice: "squad",
    label: "Squad",
    emoji: "🔰",
    value_label: "Rank",
    prefix: "",
    unit: Unit::None,
    extra: &[],
    scopes: &[ScopeKind::Server],
    periods: &[BoardPeriod::All],
    note: None,
    empty: "No squad members yet. Use /deadlock squad join.",
    ranks_users: true,
}];

/// The server's whole squad in board order.
async fn squad(
    pool: &PgPool,
    q: &BoardQuery,
) -> Result<Vec<LeaderboardEntry>, ContractError> {
    let unsupported = ContractError::UnsupportedQuery(q.board.key);
    if !BOARDS.contains(q.board) || q.period != BoardPeriod::All || q.start.is_some()
    {
        return Err(unsupported);
    }
    let Place::Server(guild) = q.place else {
        return Err(unsupported);
    };

    let mut members = players::guild_squad(pool, as_i64(guild.get())).await?;
    order_leaderboard(&mut members);
    Ok(members)
}

fn badge(member: &LeaderboardEntry) -> Badge {
    member.badge.unwrap_or(Badge::UNRANKED)
}

fn text(member: &LeaderboardEntry, ranks: &[Rank]) -> String {
    let mut text = badge_label(ranks, badge(member));

    match member.streak {
        0 => {},
        streak if streak > 0 => {
            let _ = write!(text, " · W{streak}");
        },
        streak => {
            let _ = write!(text, " · L{}", streak.unsigned_abs());
        },
    }

    text
}

pub struct DeadlockBoards {
    api: Arc<DeadlockApi>,
}

impl DeadlockBoards {
    #[must_use]
    pub const fn new(api: Arc<DeadlockApi>) -> Self {
        Self { api }
    }
}

#[async_trait]
impl BoardProvider for DeadlockBoards {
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
        let mut members = squad(pool, q).await?;
        let window = Window::new(q.page.clamp(1, MAX_PAGE), PAGE_SIZE);
        let before = usize::try_from(window.offset()).unwrap_or(usize::MAX);
        members.drain(..before.min(members.len()));
        let (members, has_next) = window.split(members);

        let ranks = if members.is_empty() {
            Vec::new()
        } else {
            // Without names the badge numbers are shown.
            timeout(RANKS_TIMEOUT, rank_names(&self.api)).await.unwrap_or_default()
        };
        let entries = members
            .iter()
            .map(|member| Entry {
                subject: Subject::User(UserId::new(as_u64(member.discord_id))),
                value: i64::from(badge(member).get()),
                extra: Vec::new(),
                text: Some(text(member, &ranks)),
                live: false,
            })
            .collect();
        Ok(BoardPage { entries, has_next })
    }

    async fn rank_of(
        &self,
        pool: &PgPool,
        q: &BoardQuery,
        user: UserId,
    ) -> Result<Option<u64>, ContractError> {
        let user = as_i64(user.get());
        Ok(squad(pool, q)
            .await?
            .iter()
            .zip(1_u64..)
            .find_map(|(member, rank)| (member.discord_id == user).then_some(rank)))
    }
}
