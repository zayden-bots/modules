use async_trait::async_trait;
use contracts::board::MAX_PAGE;
use contracts::{
    BoardDef,
    BoardGroup,
    BoardPage,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    BoardStats,
    ContractError,
    Entry,
    LedgerBoards,
    Place,
    ScopeKind,
    Subject,
    Unit,
};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_core::as_u64;
use zayden_core::paginate::{PAGE_SIZE, Window};

use crate::voice::VOICE;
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

const VOICE_TIME: BoardDef = BoardDef {
    key: VOICE.key,
    choice: "voice",
    label: "Voice time",
    emoji: "🎙️",
    value_label: "Minutes",
    prefix: "",
    unit: Unit::Text("min"),
    extra: &[],
    scopes: &[ScopeKind::Server, ScopeKind::Global],
    periods: &[BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month],
    note: None,
    empty: "Nobody has spent time in voice yet.",
    ranks_users: true,
};

static BOARDS: [BoardDef; 2] = [XP, VOICE_TIME];

static LEDGER: LedgerBoards = LedgerBoards {
    group: &GROUP,
    boards: &[VOICE_TIME],
    stats: &[BoardStats { value: &[VOICE], extra: &[] }],
};

/// The guild to filter the XP board by.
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

/// Levels from this crate's tables, and voice time from the stat ledger.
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
        if q.board.key == VOICE.key {
            return LEDGER.page(pool, q).await;
        }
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
        if q.board.key == VOICE.key {
            return LEDGER.rank_of(pool, q, user).await;
        }
        let rank = match target(q)? {
            Some(guild) => {
                RankRow::guild_user_rank(pool, q.slot, guild, user).await?
            },
            None => RankRow::user_rank(pool, q.slot, user).await?,
        };
        Ok(rank.map(i64::unsigned_abs))
    }
}
