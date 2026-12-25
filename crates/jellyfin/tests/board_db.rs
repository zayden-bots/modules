mod app;
mod caps;

use std::sync::atomic::{AtomicU64, Ordering};

use contracts::{
    BoardDef,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Place,
    StatSource,
    Subject,
};
use jellyfin::games::score::POINTS_CORRECT;
use jellyfin::games::{GUESS, Play, ScoreRow};
use jellyfin::{JELLYFIN_BOARDS, JellyfinModule};
use jiff::civil::date;
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::{CapabilityBuilder, Module};

const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);
const PERIODS: [BoardPeriod; 3] =
    [BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month];

fn board(key: &str) -> Option<&'static BoardDef> {
    JELLYFIN_BOARDS.boards().iter().find(|board| board.key == key)
}

const fn query(board: &'static BoardDef, guild: GuildId, page: u32) -> BoardQuery {
    BoardQuery {
        slot: Slot::Zayden,
        board,
        place: Place::Server(guild),
        period: BoardPeriod::All,
        start: None,
        page,
    }
}

async fn play(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    user: u64,
    rounds: &[bool],
) -> jellyfin::Result<()> {
    let caps = caps::caps(pool);
    for correct in rounds {
        static GUESSES: AtomicU64 = AtomicU64::new(0);
        let key = format!("guess:{}", GUESSES.fetch_add(1, Ordering::Relaxed));
        let play = Play {
            slot,
            guild,
            user: UserId::new(user),
            game: GUESS,
            correct: *correct,
            key: &key,
        };
        ScoreRow::record(pool, &caps, play, None).await?;
    }
    Ok(())
}

/// 23 players sharing three scores, and rows no board of `HOME` may show.
async fn seed(pool: &PgPool) -> jellyfin::Result<()> {
    let (zayden, maria) = (Slot::Zayden, Slot::Maria);
    for user in 1..=23 {
        let rounds: &[bool] = match user % 3 {
            0 => &[true],
            1 => &[true, false, true],
            _ => &[true, true, true],
        };
        play(pool, zayden, HOME, user, rounds).await?;
    }
    play(pool, zayden, HOME, 90, &[false, false]).await?;
    play(pool, zayden, AWAY, 91, &[true]).await?;
    play(pool, maria, HOME, 92, &[true]).await
}

async fn entries(
    pool: &PgPool,
    mut q: BoardQuery,
) -> Result<Vec<Entry>, ContractError> {
    let mut entries = Vec::new();
    loop {
        let page = JELLYFIN_BOARDS.page(pool, &q).await?;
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
    let boards: Vec<_> = JELLYFIN_BOARDS
        .boards()
        .iter()
        .map(|board| (board.key, board.choice, board.label))
        .collect();

    assert_eq!(boards, [
        ("jellyfin.all", "all", "All games"),
        ("jellyfin.guess", GUESS, "Guess the title"),
    ]);
    assert_eq!(JELLYFIN_BOARDS.group().option, "game");
    assert!(JELLYFIN_BOARDS.boards().iter().all(|board| board.periods == PERIODS));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_module_offers_its_boards_and_stats(pool: PgPool) {
    let mut builder = CapabilityBuilder::new();
    JellyfinModule::new(None).provide(&mut builder);
    let caps = builder.build(app::app(&pool));

    let boards: Vec<_> = caps
        .offered::<dyn BoardProvider>()
        .into_iter()
        .map(|(module, provider)| (module, provider.group().name))
        .collect();
    assert_eq!(boards, [("jellyfin", "jellyfin")]);

    let sources = caps.offered::<dyn StatSource>();
    let (module, source) = sources.first().unwrap();
    assert_eq!(*module, "jellyfin");
    let described: Vec<_> =
        source.stats().iter().map(|stat| (stat.key, stat.describe(2))).collect();
    assert_eq!(described, [(
        "jellyfin.guess",
        "2 points in Guess the title".to_owned()
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_game_board_is_ordered_by_points_then_who_got_there_first(pool: PgPool) {
    seed(&pool).await.unwrap();
    let guess = board("jellyfin.guess").unwrap();
    let found = entries(&pool, query(guess, HOME, 1)).await.unwrap();

    let by_points = |rest: u64| (1..=23).filter(move |user| user % 3 == rest);
    let expected: Vec<u64> =
        by_points(2).chain(by_points(1)).chain(by_points(0)).collect();
    assert_eq!(users(&found), expected);
    assert_eq!(found[0], Entry {
        subject: Subject::User(UserId::new(2)),
        value: i64::from(3 * POINTS_CORRECT),
        extra: vec![3, 3],
        text: None,
        live: false,
    });
    assert_eq!(found[8].value, i64::from(2 * POINTS_CORRECT));
    assert_eq!(found[8].extra, [2, 3]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_wrong_answer_does_not_move_a_tie(pool: PgPool) {
    for user in [9, 3, 5] {
        play(&pool, Slot::Zayden, HOME, user, &[true]).await.unwrap();
    }
    let q = query(board("jellyfin.guess").unwrap(), HOME, 1);
    assert_eq!(users(&entries(&pool, q).await.unwrap()), [9, 3, 5]);

    play(&pool, Slot::Zayden, HOME, 9, &[false]).await.unwrap();
    let found = entries(&pool, q).await.unwrap();
    assert_eq!(users(&found), [9, 3, 5]);
    assert_eq!(found[0].extra, [1, 2]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn all_games_holds_the_one_game_there_is(pool: PgPool) {
    seed(&pool).await.unwrap();
    let all = board("jellyfin.all").unwrap();
    let guess = board("jellyfin.guess").unwrap();

    let found = entries(&pool, query(all, HOME, 1)).await.unwrap();

    assert_eq!(found.len(), 23);
    assert_eq!(found, entries(&pool, query(guess, HOME, 1)).await.unwrap());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_eleventh_player_makes_a_next_page(pool: PgPool) {
    let guess = board("jellyfin.guess").unwrap();
    for user in 1..=10 {
        play(&pool, Slot::Zayden, HOME, user, &[true]).await.unwrap();
    }
    let page = JELLYFIN_BOARDS.page(&pool, &query(guess, HOME, 1)).await.unwrap();
    assert_eq!((page.entries.len(), page.has_next), (10, false));

    play(&pool, Slot::Zayden, HOME, 11, &[true]).await.unwrap();
    let page = JELLYFIN_BOARDS.page(&pool, &query(guess, HOME, 1)).await.unwrap();
    assert_eq!((page.entries.len(), page.has_next), (10, true));
    let page = JELLYFIN_BOARDS.page(&pool, &query(guess, HOME, 2)).await.unwrap();
    assert_eq!((users(&page.entries), page.has_next), (vec![11], false));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn guilds_and_slots_are_separate(pool: PgPool) {
    seed(&pool).await.unwrap();
    let guess = board("jellyfin.guess").unwrap();

    let away = entries(&pool, query(guess, AWAY, 1)).await.unwrap();
    assert_eq!(users(&away), [91]);

    let maria = BoardQuery { slot: Slot::Maria, ..query(guess, HOME, 1) };
    assert_eq!(users(&entries(&pool, maria).await.unwrap()), [92]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn weeks_and_months_hold_their_own_scores(pool: PgPool) {
    seed(&pool).await.unwrap();
    let all = query(board("jellyfin.all").unwrap(), HOME, 1);
    let expected = entries(&pool, all).await.unwrap();

    for period in [BoardPeriod::Week, BoardPeriod::Month] {
        let running = BoardQuery { period, ..all };
        assert_eq!(entries(&pool, running).await.unwrap(), expected, "{period:?}");

        let closed = BoardQuery { start: Some(date(2000, 1, 3)), ..running };
        assert_eq!(entries(&pool, closed).await.unwrap(), [], "{period:?}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn jellyfin_ranks_equal_page_positions(pool: PgPool) {
    seed(&pool).await.unwrap();

    for period in PERIODS {
        for (key, ranked) in [("jellyfin.all", 23), ("jellyfin.guess", 23)] {
            let q = BoardQuery { period, ..query(board(key).unwrap(), HOME, 1) };
            let found = users(&entries(&pool, q).await.unwrap());
            assert_eq!(found.len(), ranked, "{key}");
            for (user, position) in found.into_iter().zip(1..) {
                let rank = JELLYFIN_BOARDS
                    .rank_of(&pool, &q, UserId::new(user))
                    .await
                    .unwrap();
                assert_eq!(rank, Some(position), "{key} {user}");
            }
            for absent in [90, 91, 92, 999] {
                let rank = JELLYFIN_BOARDS
                    .rank_of(&pool, &q, UserId::new(absent))
                    .await
                    .unwrap();
                assert_eq!(rank, None, "{key} {absent}");
            }
        }
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unserved_jellyfin_queries_are_errors(pool: PgPool) {
    let q = query(board("jellyfin.guess").unwrap(), HOME, 1);
    let channel = Place::Channel { guild: HOME, channel: GenericChannelId::new(3) };

    for q in [
        BoardQuery { place: Place::Global, ..q },
        BoardQuery { place: channel, ..q },
        BoardQuery { start: Some(date(2000, 1, 3)), ..q },
    ] {
        assert!(matches!(
            JELLYFIN_BOARDS.page(&pool, &q).await,
            Err(ContractError::UnsupportedQuery("jellyfin.guess"))
        ));
        assert!(matches!(
            JELLYFIN_BOARDS.rank_of(&pool, &q, UserId::new(1)).await,
            Err(ContractError::UnsupportedQuery("jellyfin.guess"))
        ));
    }
}
