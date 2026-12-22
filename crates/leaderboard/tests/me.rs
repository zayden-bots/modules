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
    Place,
    ScopeKind,
    Unit,
};
use leaderboard::me::{Ranked, ranks, render};
use serde_json::Value;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

const GUILD: GuildId = GuildId::new(1);
const USER: UserId = UserId::new(2);

const BASE: BoardDef = BoardDef {
    key: "games.pie",
    choice: "pie",
    label: "Pie",
    emoji: "🥧",
    value_label: "Points",
    prefix: "",
    unit: Unit::None,
    extra: &[],
    scopes: &[ScopeKind::Global, ScopeKind::Server],
    periods: &[BoardPeriod::Month, BoardPeriod::All],
    note: None,
    empty: "Empty.",
    ranks_users: true,
};

static GAMES: BoardGroup =
    BoardGroup { name: "games", description: "Games.", option: "game" };
static LEVELS: BoardGroup =
    BoardGroup { name: "levels", description: "Levels.", option: "board" };

static GAME_BOARDS: [BoardDef; 7] = [
    BASE,
    BoardDef { key: "games.broken", ..BASE },
    BoardDef { key: "games.unranked", ..BASE },
    BoardDef { key: "games.global", scopes: &[ScopeKind::Global], ..BASE },
    BoardDef { key: "games.monthly", periods: &[BoardPeriod::Month], ..BASE },
    BoardDef { key: "games.channels", ranks_users: false, ..BASE },
    BoardDef { key: "games.word", label: "Word", emoji: "🔤", ..BASE },
];
static LEVEL_BOARDS: [BoardDef; 1] =
    [BoardDef { key: "levels.xp", label: "XP", emoji: "✨", ..BASE }];

struct Fake {
    group: &'static BoardGroup,
    boards: &'static [BoardDef],
}

#[async_trait]
impl BoardProvider for Fake {
    fn group(&self) -> &'static BoardGroup {
        self.group
    }

    fn boards(&self) -> &'static [BoardDef] {
        self.boards
    }

    async fn page(
        &self,
        _pool: &PgPool,
        _q: &BoardQuery,
    ) -> Result<BoardPage, ContractError> {
        Ok(BoardPage { entries: Vec::new(), has_next: false })
    }

    async fn rank_of(
        &self,
        _pool: &PgPool,
        q: &BoardQuery,
        user: UserId,
    ) -> Result<Option<u64>, ContractError> {
        assert_eq!(user, USER);
        assert_eq!(q.slot, Slot::Maria);
        assert_eq!(q.place, Place::Server(GUILD));
        assert_eq!(q.period, BoardPeriod::All);
        match q.board.key {
            "games.broken" => Err(ContractError::UnsupportedQuery(q.board.key)),
            "games.unranked" => Ok(None),
            "games.pie" => Ok(Some(12)),
            _ => Ok(Some(2)),
        }
    }
}

const fn ranked(
    rank: u64,
    group: &'static BoardGroup,
    board: &'static BoardDef,
) -> Ranked {
    Ranked { rank, group, board }
}

fn rendered(ranked: Vec<Ranked>) -> Value {
    serde_json::to_value(render(ranked)).unwrap_or_default()
}

#[tokio::test]
async fn ranks_cover_server_boards_and_skip_failures() {
    let pool = PgPool::connect_lazy("postgres://localhost/unused").unwrap();
    let providers: Vec<(&'static str, Arc<dyn BoardProvider>)> = vec![
        ("games", Arc::new(Fake { group: &GAMES, boards: &GAME_BOARDS })),
        ("levels", Arc::new(Fake { group: &LEVELS, boards: &LEVEL_BOARDS })),
    ];

    let found = ranks(&pool, Slot::Maria, GUILD, USER, providers).await;

    assert_eq!(found, [
        ranked(12, &GAMES, &GAME_BOARDS[0]),
        ranked(2, &GAMES, &GAME_BOARDS[6]),
        ranked(2, &LEVELS, &LEVEL_BOARDS[0]),
    ]);
}

#[test]
fn ranks_are_sorted_and_ties_keep_provider_order() {
    let embed = rendered(vec![
        ranked(12, &GAMES, &GAME_BOARDS[0]),
        ranked(2, &GAMES, &GAME_BOARDS[6]),
        ranked(2, &LEVELS, &LEVEL_BOARDS[0]),
        ranked(1, &GAMES, &GAME_BOARDS[0]),
    ]);

    assert_eq!(embed["title"], "📊 Your ranks · This server");
    assert_eq!(
        embed["description"],
        "🥇 🥧 Games · Pie\n🥈 🔤 Games · Word\n🥈 ✨ Levels · XP\n#12 🥧 Games · Pie"
    );
}

#[test]
fn no_ranks_say_so() {
    assert_eq!(
        rendered(Vec::new())["description"],
        "You're not on any board here yet."
    );
}
