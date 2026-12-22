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
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_core::as_u64;
use zayden_core::paginate::{PAGE_SIZE, Window};

use crate::{LeaderboardRow, RankRow};

static GROUP: BoardGroup = BoardGroup {
    name: "levels",
    description: "Who's chatting the most.",
    option: "board",
};

const XP: BoardDef = BoardDef {
    key: "levels.xp",
    choice: "xp",
    label: "Levels",
    emoji: "📈",
    value_label: "Level",
    prefix: "Level ",
    unit: Unit::None,
    extra: &["Total XP", "Messages"],
    scopes: &[ScopeKind::Server, ScopeKind::Global],
    periods: &[BoardPeriod::All],
    note: None,
    empty: "Nobody has earned XP yet.",
    ranks_users: true,
};

static BOARDS: [BoardDef; 1] = [XP];

/// The guild to filter by.
fn target(q: &BoardQuery) -> Result<Option<GuildId>, ContractError> {
    let unsupported = ContractError::UnsupportedQuery(q.board.key);
    if q.board.key != XP.key || q.period != BoardPeriod::All {
        return Err(unsupported);
    }
    match q.place {
        Place::Server(guild) => Ok(Some(guild)),
        Place::Global => Ok(None),
        Place::Channel { .. } => Err(unsupported),
    }
}

pub struct LevelsBoards;

#[async_trait]
impl BoardProvider for LevelsBoards {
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
        let guild = target(q)?;
        let window = Window::new(q.page.min(MAX_PAGE), PAGE_SIZE);
        let page = i64::from(window.page);
        let limit = window.fetch_limit();
        let rows = match guild {
            Some(guild) => {
                LeaderboardRow::guild_leaderboard(pool, q.slot, guild, page, limit)
                    .await?
            },
            None => {
                LeaderboardRow::global_leaderboard(pool, q.slot, page, limit).await?
            },
        };
        let (rows, has_next) = window.split(rows);
        let entries = rows
            .into_iter()
            .map(|row| Entry {
                subject: Subject::User(UserId::new(as_u64(row.user_id))),
                value: i64::from(row.level),
                extra: vec![row.total_xp, row.message_count],
                text: None,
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
        let rank = match target(q)? {
            Some(guild) => {
                RankRow::guild_user_rank(pool, q.slot, guild, user).await?
            },
            None => RankRow::user_rank(pool, q.slot, user).await?,
        };
        Ok(rank.map(i64::unsigned_abs))
    }
}
