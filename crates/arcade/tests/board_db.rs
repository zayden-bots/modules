mod caps;

use std::sync::atomic::{AtomicU64, Ordering};

use arcade::activity::game_won;
use arcade::{ARCADE_BOARDS, ArcadeModule, Game, scores};
use contracts::{
    BoardDef,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Place,
    StatRef,
    StatSource,
    Subject,
};
use jiff::civil::date;
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::{CapabilityBuilder, Module, as_u64};

const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);
const USERS: i32 = 23;
const PERIODS: [BoardPeriod; 3] =
    [BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month];

fn board(game: Game) -> Option<&'static BoardDef> {
    ARCADE_BOARDS.boards().iter().find(|board| board.choice == game.as_str())
}

const fn query(board: &'static BoardDef, place: Place, page: u32) -> BoardQuery {
    BoardQuery {
        slot: Slot::Zayden,
        board,
        place,
        period: BoardPeriod::All,
        start: None,
        page,
    }
}

async fn award(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    user: i64,
    game: Game,
    points: i32,
) -> arcade::Result<()> {
    static GAMES: AtomicU64 = AtomicU64::new(1);
    let won = game_won(
        guild,
        slot,
        UserId::new(as_u64(user)),
        GenericChannelId::new(3),
        GAMES.fetch_add(1, Ordering::Relaxed),
    );
    scores::award(pool, &caps::caps(pool), &won, game, points).await
}

/// Every score is shared by several users, some of them with a different best.
async fn seed(pool: &PgPool) -> arcade::Result<()> {
    let zayden = Slot::Zayden;
    for user in 1..=USERS {
        let id = i64::from(user);
        let points = user % 4 + 1;
        award(pool, zayden, HOME, id, Game::Pie, points).await?;
        award(pool, zayden, HOME, id, Game::Pie, 5 - points).await?;
        if user % 3 == 0 {
            award(pool, zayden, AWAY, id, Game::Pie, 2).await?;
        }
    }
    award(pool, zayden, AWAY, 100, Game::Pie, 50).await?;
    award(pool, zayden, HOME, 101, Game::Hangman, 9).await?;
    award(pool, Slot::Maria, HOME, 102, Game::Pie, 90).await
}

async fn entries(
    pool: &PgPool,
    mut q: BoardQuery,
) -> Result<Vec<Entry>, ContractError> {
    let mut entries = Vec::new();
    loop {
        let page = ARCADE_BOARDS.page(pool, &q).await?;
        entries.extend(page.entries);
        if !page.has_next {
            return Ok(entries);
        }
        q.page += 1;
    }
}

fn users(entries: &[Entry]) -> Vec<u64> {
    entries
        .iter()
        .filter_map(|entry| {
            if let Subject::User(user) = entry.subject {
                Some(user.get())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn boards_follow_the_contract() {
    let games: Vec<_> = Game::ALL
        .iter()
        .map(|game| (format!("arcade.{}", game.as_str()), game.label()))
        .collect();
    let boards: Vec<_> = ARCADE_BOARDS
        .boards()
        .iter()
        .map(|board| (board.key.to_owned(), board.label))
        .collect();

    assert_eq!(boards, games);
    assert_eq!(ARCADE_BOARDS.group().option, "game");
    assert!(ARCADE_BOARDS.boards().iter().all(|board| board.periods == PERIODS));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_module_offers_its_boards_and_stats(pool: PgPool) {
    award(&pool, Slot::Zayden, HOME, 10, Game::Scramble, 4).await.unwrap();

    let mut builder = CapabilityBuilder::new();
    ArcadeModule::new().provide(&mut builder);
    let caps = builder.build(caps::app(&pool));

    let boards: Vec<_> = caps
        .offered::<dyn BoardProvider>()
        .into_iter()
        .map(|(module, provider)| (module, provider.group().name))
        .collect();
    assert_eq!(boards, [("arcade", "arcade")]);

    let sources = caps.offered::<dyn StatSource>();
    let (module, source) = sources.first().unwrap();
    assert_eq!(*module, "arcade");
    let described: Vec<_> =
        source.stats().iter().map(|stat| (stat.key, stat.describe(2))).collect();
    assert_eq!(described, [
        ("arcade.pie", "2 points in Pie Catch".to_owned()),
        ("arcade.hangman", "2 points in Hangman".to_owned()),
        ("arcade.scramble", "2 points in Word Scramble".to_owned()),
    ]);

    let mut conn = pool.acquire().await.unwrap();
    let scramble =
        StatRef { slot: Slot::Zayden, guild: HOME, stat: "arcade.scramble" };
    let value = source.value(&mut conn, scramble, UserId::new(10)).await.unwrap();
    assert_eq!(value, 4);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pages_follow_the_order_scores_were_reached(pool: PgPool) {
    seed(&pool).await.unwrap();
    let pie = board(Game::Pie).unwrap();

    let mut found = Vec::new();
    for number in 1..=4 {
        let page = ARCADE_BOARDS
            .page(&pool, &query(pie, Place::Server(HOME), number))
            .await
            .unwrap();
        assert_eq!(page.has_next, number < 3, "{number}");
        found.extend(page.entries);
    }

    let expected: Vec<Entry> = (1..=23)
        .map(|user: u64| Entry {
            subject: Subject::User(UserId::new(user)),
            value: 5,
            extra: vec![if matches!(user % 4, 1 | 2) { 3 } else { 4 }],
            text: None,
            live: false,
        })
        .collect();
    assert_eq!(found, expected);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn ties_go_to_whoever_got_there_first(pool: PgPool) {
    for (user, points) in [(9, 2), (3, 1), (5, 2), (3, 1)] {
        award(&pool, Slot::Zayden, HOME, user, Game::Pie, points).await.unwrap();
    }
    let q = query(board(Game::Pie).unwrap(), Place::Server(HOME), 1);

    assert_eq!(users(&entries(&pool, q).await.unwrap()), [9, 5, 3]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn scopes_games_and_slots_are_separate(pool: PgPool) {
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
        text: None,
        live: false,
    });
    assert_eq!(global[1].value, 7);

    let hangman = board(Game::Hangman).unwrap();
    let found =
        entries(&pool, query(hangman, Place::Server(HOME), 1)).await.unwrap();
    assert_eq!(users(&found), [101]);

    let maria =
        BoardQuery { slot: Slot::Maria, ..query(pie, Place::Server(HOME), 1) };
    assert_eq!(users(&entries(&pool, maria).await.unwrap()), [102]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn weeks_and_months_hold_their_own_scores(pool: PgPool) {
    seed(&pool).await.unwrap();
    let all = query(board(Game::Pie).unwrap(), Place::Global, 1);
    let expected = entries(&pool, all).await.unwrap();

    for period in [BoardPeriod::Week, BoardPeriod::Month] {
        let running = BoardQuery { period, ..all };
        assert_eq!(entries(&pool, running).await.unwrap(), expected, "{period:?}");

        let closed = BoardQuery { start: Some(date(2000, 1, 3)), ..running };
        assert_eq!(entries(&pool, closed).await.unwrap(), [], "{period:?}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn rank_equals_the_position_on_the_page(pool: PgPool) {
    seed(&pool).await.unwrap();
    let pie = board(Game::Pie).unwrap();

    for period in PERIODS {
        for (place, ranked) in [
            (Place::Server(HOME), 23),
            (Place::Server(AWAY), 8),
            (Place::Global, 24),
        ] {
            let q = BoardQuery { period, ..query(pie, place, 1) };
            let found = users(&entries(&pool, q).await.unwrap());
            assert_eq!(found.len(), ranked, "{place:?}");
            for (user, position) in found.into_iter().zip(1..) {
                let rank = ARCADE_BOARDS
                    .rank_of(&pool, &q, UserId::new(user))
                    .await
                    .unwrap();
                assert_eq!(rank, Some(position), "{place:?} {user}");
            }
            for absent in [101, 102, 999] {
                let rank = ARCADE_BOARDS
                    .rank_of(&pool, &q, UserId::new(absent))
                    .await
                    .unwrap();
                assert_eq!(rank, None);
            }
        }
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unserved_queries_are_errors(pool: PgPool) {
    let pie = board(Game::Pie).unwrap();
    let channel = Place::Channel { guild: HOME, channel: GenericChannelId::new(3) };
    let dated_all_time = BoardQuery {
        start: Some(date(2000, 1, 3)),
        ..query(pie, Place::Server(HOME), 1)
    };

    for q in [query(pie, channel, 1), dated_all_time] {
        assert!(matches!(
            ARCADE_BOARDS.page(&pool, &q).await,
            Err(ContractError::UnsupportedQuery("arcade.pie"))
        ));
        assert!(matches!(
            ARCADE_BOARDS.rank_of(&pool, &q, UserId::new(1)).await,
            Err(ContractError::UnsupportedQuery("arcade.pie"))
        ));
    }
}
