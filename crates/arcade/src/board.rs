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
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_core::{as_i64, as_u64};

use crate::game::Game;
use crate::scores;

static GROUP: BoardGroup =
    BoardGroup { name: "arcade", description: "Arcade scores.", option: "game" };

static BOARDS: [BoardDef; 3] = [
    board("arcade.pie", Game::Pie, "🥧"),
    board("arcade.hangman", Game::Hangman, "🪢"),
    board("arcade.scramble", Game::Scramble, "🔤"),
];

const fn board(key: &'static str, game: Game, emoji: &'static str) -> BoardDef {
    BoardDef {
        key,
        choice: game.as_str(),
        label: game.label(),
        emoji,
        value_label: "Points",
        prefix: "",
        unit: Unit::Text("pts"),
        extra: &["Best"],
        scopes: &[ScopeKind::Server, ScopeKind::Global],
        periods: &[BoardPeriod::All],
        note: None,
        empty: "No scores yet.",
        ranks_users: true,
    }
}

/// The game, and the guild to filter by.
fn target(q: &BoardQuery) -> Result<(Game, Option<i64>), ContractError> {
    let unsupported = ContractError::UnsupportedQuery(q.board.key);
    let guild = match q.place {
        Place::Server(guild) => Some(as_i64(guild.get())),
        Place::Global => None,
        Place::Channel { .. } => return Err(unsupported),
    };
    let game = Game::parse(q.board.choice).ok_or(unsupported)?;
    Ok((game, guild))
}

pub struct ArcadeBoards;

#[async_trait]
impl BoardProvider for ArcadeBoards {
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
        let (game, guild) = target(q)?;
        let page = scores::page(pool, q.slot, game, guild, q.page).await?;
        let entries = page
            .rows
            .into_iter()
            .map(|row| Entry {
                subject: Subject::User(UserId::new(as_u64(row.user_id))),
                value: row.score,
                extra: vec![i64::from(row.best)],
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
        let (game, guild) = target(q)?;
        let rank =
            scores::rank(pool, q.slot, game, guild, as_i64(user.get())).await?;
        Ok(rank.map(i64::unsigned_abs))
    }
}
