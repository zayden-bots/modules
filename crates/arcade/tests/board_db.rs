use arcade::{ArcadeBoards, Game, scores};
use contracts::{
    BoardDef,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Place,
    Subject,
};
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::{as_i64, as_u64};

const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);
const USERS: i32 = 23;

fn board(game: Game) -> Option<&'static BoardDef> {
    ArcadeBoards.boards().iter().find(|board| board.choice == game.as_str())
}

const fn query(board: &'static BoardDef, place: Place, page: u32) -> BoardQuery {
    BoardQuery { slot: Slot::Zayden, board, place, period: BoardPeriod::All, page }
}

/// Every score is shared by several users, some of them with a different best.
async fn seed(pool: &PgPool) -> arcade::Result<()> {
    let (zayden, home, away) =
        (Slot::Zayden, as_i64(HOME.get()), as_i64(AWAY.get()));
    for user in 1..=USERS {
        let id = i64::from(user);
        let points = user % 4 + 1;
        scores::award(pool, zayden, home, id, Game::Pie, points).await?;
        scores::award(pool, zayden, home, id, Game::Pie, 5 - points).await?;
        if user % 3 == 0 {
            scores::award(pool, zayden, away, id, Game::Pie, 2).await?;
        }
    }
    scores::award(pool, zayden, away, 100, Game::Pie, 50).await?;
    scores::award(pool, zayden, home, 101, Game::Hangman, 9).await?;
    scores::award(pool, Slot::Maria, home, 102, Game::Pie, 90).await
}

async fn entries(
    pool: &PgPool,
    mut q: BoardQuery,
) -> Result<Vec<Entry>, ContractError> {
    let mut entries = Vec::new();
    loop {
        let page = ArcadeBoards.page(pool, &q).await?;
        entries.extend(page.entries);
        if !page.has_next {
            return Ok(entries);
        }
        q.page += 1;
    }
}

fn users(entries: &[Entry]) -> Vec<UserId> {
    entries
        .iter()
        .filter_map(|entry| {
            if let Subject::User(user) = entry.subject { Some(user) } else { None }
        })
        .collect()
}

#[test]
fn boards_follow_the_contract() {
    let games: Vec<_> = Game::ALL
        .iter()
        .map(|game| (format!("arcade.{}", game.as_str()), game.label()))
        .collect();
    let boards: Vec<_> = ArcadeBoards
        .boards()
        .iter()
        .map(|board| (board.key.to_owned(), board.label))
        .collect();

    assert_eq!(boards, games);
    assert_eq!(ArcadeBoards.group().option, "game");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pages_equal_the_score_pages(pool: PgPool) {
    seed(&pool).await.unwrap();
    let pie = board(Game::Pie).unwrap();

    for (place, guild) in [(Place::Server(HOME), Some(1)), (Place::Global, None)] {
        for number in 1..=4 {
            let page =
                ArcadeBoards.page(&pool, &query(pie, place, number)).await.unwrap();
            let expected =
                scores::page(&pool, Slot::Zayden, Game::Pie, guild, number)
                    .await
                    .unwrap();
            let rows: Vec<_> = expected
                .rows
                .iter()
                .map(|row| Entry {
                    subject: Subject::User(UserId::new(as_u64(row.user_id))),
                    value: row.score,
                    extra: vec![i64::from(row.best)],
                    live: false,
                })
                .collect();

            assert_eq!(page.entries, rows);
            assert_eq!(page.has_next, expected.has_next);
            assert_eq!(page.has_next, number < 3);
        }
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn scopes_and_games_are_separate(pool: PgPool) {
    seed(&pool).await.unwrap();
    let pie = board(Game::Pie).unwrap();

    let server = entries(&pool, query(pie, Place::Server(HOME), 1)).await.unwrap();
    assert_eq!(server.len(), 23);
    assert!(server.iter().all(|entry| entry.value == 5));

    let global = entries(&pool, query(pie, Place::Global, 1)).await.unwrap();
    assert_eq!(global.len(), 24);
    assert_eq!(global[0], Entry {
        subject: Subject::User(UserId::new(100)),
        value: 50,
        extra: vec![50],
        live: false,
    });
    assert_eq!(global[1].value, 7);

    let hangman = board(Game::Hangman).unwrap();
    let found =
        entries(&pool, query(hangman, Place::Server(HOME), 1)).await.unwrap();
    assert_eq!(users(&found), [101]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn rank_equals_the_position_on_the_page(pool: PgPool) {
    seed(&pool).await.unwrap();
    let pie = board(Game::Pie).unwrap();

    for (place, ranked) in
        [(Place::Server(HOME), 23), (Place::Server(AWAY), 8), (Place::Global, 24)]
    {
        let q = query(pie, place, 1);
        let found = users(&entries(&pool, q).await.unwrap());
        assert_eq!(found.len(), ranked, "{place:?}");
        for (user, position) in found.into_iter().zip(1..) {
            let rank = ArcadeBoards.rank_of(&pool, &q, user).await.unwrap();
            assert_eq!(rank, Some(position), "{place:?} {user}");
        }
        for absent in [101, 102, 999] {
            let rank =
                ArcadeBoards.rank_of(&pool, &q, UserId::new(absent)).await.unwrap();
            assert_eq!(rank, None);
        }
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_channel_board_is_not_supported(pool: PgPool) {
    let place = Place::Channel { guild: HOME, channel: GenericChannelId::new(3) };
    let q = query(board(Game::Pie).unwrap(), place, 1);

    assert!(matches!(
        ArcadeBoards.page(&pool, &q).await,
        Err(ContractError::UnsupportedQuery("arcade.pie"))
    ));
    assert!(matches!(
        ArcadeBoards.rank_of(&pool, &q, UserId::new(1)).await,
        Err(ContractError::UnsupportedQuery("arcade.pie"))
    ));
}
