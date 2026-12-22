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
use jellyfin::JellyfinBoards;
use jellyfin::games::score::POINTS_CORRECT;
use jellyfin::games::{GUESS, ScoreRow, TRIVIA};
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);

fn board(key: &str) -> Option<&'static BoardDef> {
    JellyfinBoards.boards().iter().find(|board| board.key == key)
}

const fn query(board: &'static BoardDef, guild: GuildId, page: u32) -> BoardQuery {
    BoardQuery {
        slot: Slot::Zayden,
        board,
        place: Place::Server(guild),
        period: BoardPeriod::All,
        page,
    }
}

async fn play(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    user: u64,
    game: &str,
    rounds: &[bool],
) -> sqlx::Result<()> {
    for correct in rounds {
        ScoreRow::record(
            pool,
            slot,
            guild,
            UserId::new(user),
            "player",
            game,
            *correct,
        )
        .await?;
    }
    Ok(())
}

/// 23 guess players sharing three scores, 11 trivia players, and rows no board
/// of `HOME` may show.
async fn seed(pool: &PgPool) -> sqlx::Result<()> {
    let (zayden, maria) = (Slot::Zayden, Slot::Maria);
    for user in 1..=23 {
        let rounds: &[bool] = match user % 3 {
            0 => &[true],
            1 => &[true, false, true],
            _ => &[true, true, true],
        };
        play(pool, zayden, HOME, user, GUESS, rounds).await?;
    }
    for user in 20..=30 {
        play(pool, zayden, HOME, user, TRIVIA, &[true]).await?;
    }
    play(pool, zayden, HOME, 90, GUESS, &[false, false]).await?;
    play(pool, zayden, AWAY, 91, GUESS, &[true]).await?;
    play(pool, maria, HOME, 92, GUESS, &[true]).await
}

async fn entries(
    pool: &PgPool,
    mut q: BoardQuery,
) -> Result<Vec<Entry>, ContractError> {
    let mut entries = Vec::new();
    loop {
        let page = JellyfinBoards.page(pool, &q).await?;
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
    let boards: Vec<_> = JellyfinBoards
        .boards()
        .iter()
        .map(|board| (board.key, board.choice, board.label))
        .collect();

    assert_eq!(boards, [
        ("jellyfin.all", "all", "All games"),
        ("jellyfin.guess", GUESS, "Guess the title"),
        ("jellyfin.trivia", TRIVIA, "Watch trivia"),
    ]);
    assert_eq!(JellyfinBoards.group().option, "game");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_game_board_is_ordered_by_points_then_user(pool: PgPool) {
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
        live: false,
    });
    assert_eq!(found[8].value, i64::from(2 * POINTS_CORRECT));
    assert_eq!(found[8].extra, [2, 3]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn all_games_are_added_up(pool: PgPool) {
    seed(&pool).await.unwrap();
    let all = board("jellyfin.all").unwrap();
    let found = entries(&pool, query(all, HOME, 1)).await.unwrap();

    assert_eq!(found.len(), 30);
    assert_eq!(found[0], Entry {
        subject: Subject::User(UserId::new(20)),
        value: i64::from(4 * POINTS_CORRECT),
        extra: vec![4, 4],
        live: false,
    });
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_eleventh_player_makes_a_next_page(pool: PgPool) {
    let trivia = board("jellyfin.trivia").unwrap();
    for user in 1..=10 {
        play(&pool, Slot::Zayden, HOME, user, TRIVIA, &[true]).await.unwrap();
    }
    let page = JellyfinBoards.page(&pool, &query(trivia, HOME, 1)).await.unwrap();
    assert_eq!((page.entries.len(), page.has_next), (10, false));

    play(&pool, Slot::Zayden, HOME, 11, TRIVIA, &[true]).await.unwrap();
    let page = JellyfinBoards.page(&pool, &query(trivia, HOME, 1)).await.unwrap();
    assert_eq!((page.entries.len(), page.has_next), (10, true));
    let page = JellyfinBoards.page(&pool, &query(trivia, HOME, 2)).await.unwrap();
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
async fn jellyfin_ranks_equal_page_positions(pool: PgPool) {
    seed(&pool).await.unwrap();

    for (key, ranked) in
        [("jellyfin.all", 30), ("jellyfin.guess", 23), ("jellyfin.trivia", 11)]
    {
        let q = query(board(key).unwrap(), HOME, 1);
        let found = users(&entries(&pool, q).await.unwrap());
        assert_eq!(found.len(), ranked, "{key}");
        for (user, position) in found.into_iter().zip(1..) {
            let rank =
                JellyfinBoards.rank_of(&pool, &q, UserId::new(user)).await.unwrap();
            assert_eq!(rank, Some(position), "{key} {user}");
        }
        for absent in [90, 91, 92, 999] {
            let rank = JellyfinBoards
                .rank_of(&pool, &q, UserId::new(absent))
                .await
                .unwrap();
            assert_eq!(rank, None, "{key} {absent}");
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
        BoardQuery { period: BoardPeriod::Week, ..q },
        BoardQuery { period: BoardPeriod::Month, ..q },
    ] {
        assert!(matches!(
            JellyfinBoards.page(&pool, &q).await,
            Err(ContractError::UnsupportedQuery("jellyfin.guess"))
        ));
        assert!(matches!(
            JellyfinBoards.rank_of(&pool, &q, UserId::new(1)).await,
            Err(ContractError::UnsupportedQuery("jellyfin.guess"))
        ));
    }
}
