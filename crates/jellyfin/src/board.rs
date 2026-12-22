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
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;

use crate::games::{GUESS, ScoreRow, TRIVIA};

const ALL: &str = "all";

static GROUP: BoardGroup = BoardGroup {
    name: "jellyfin",
    description: "Movie and show game scores.",
    option: "game",
};

static BOARDS: [BoardDef; 3] = [
    board("jellyfin.all", ALL, "All games", "🎬"),
    board("jellyfin.guess", GUESS, "Guess the title", "🖼️"),
    board("jellyfin.trivia", TRIVIA, "Watch trivia", "🍿"),
];

const fn board(
    key: &'static str,
    choice: &'static str,
    label: &'static str,
    emoji: &'static str,
) -> BoardDef {
    BoardDef {
        key,
        choice,
        label,
        emoji,
        value_label: "Points",
        prefix: "",
        unit: Unit::Text("pts"),
        extra: &["Correct", "Played"],
        scopes: &[ScopeKind::Server],
        periods: &[BoardPeriod::All],
        note: None,
        empty: "No scores yet.",
        ranks_users: true,
    }
}

/// The guild, and the game to filter by.
fn target(q: &BoardQuery) -> Result<(GuildId, Option<&'static str>), ContractError> {
    match (q.place, q.period) {
        (Place::Server(guild), BoardPeriod::All) if BOARDS.contains(q.board) => {
            Ok((guild, Some(q.board.choice).filter(|game| *game != ALL)))
        },
        _ => Err(ContractError::UnsupportedQuery(q.board.key)),
    }
}

pub struct JellyfinBoards;

#[async_trait]
impl BoardProvider for JellyfinBoards {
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
        let (guild, game) = target(q)?;
        let (rows, has_next) =
            ScoreRow::page(pool, q.slot, guild, game, q.page).await?;
        let entries = rows
            .into_iter()
            .map(|row| Entry {
                subject: Subject::User(row.user()),
                value: i64::from(row.points),
                extra: vec![i64::from(row.correct), i64::from(row.played)],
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
        let (guild, game) = target(q)?;
        let rank = ScoreRow::rank(pool, q.slot, guild, game, user).await?;
        Ok(rank.map(i64::unsigned_abs))
    }
}
