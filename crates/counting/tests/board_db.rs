use std::sync::Arc;

use contracts::board::MAX_PAGE;
use contracts::{
    BoardDef,
    BoardPage,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Place,
    ScopeKind,
    Subject,
};
use counting::leaderboard::{Board, Period};
use counting::settings::{self, RulesPatch};
use counting::state::CountingState;
use counting::{CountingBoards, CountingError};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };
const SERVER: Place = Place::Server(HOME);
const CHANNEL: Place =
    Place::Channel { guild: HOME, channel: GenericChannelId::new(10) };

fn boards() -> CountingBoards {
    CountingBoards::new(Arc::new(CountingState::new()))
}

fn query(key: &str, place: Place, period: BoardPeriod) -> Option<BoardQuery> {
    let board = boards().boards().iter().find(|board| board.key == key)?;
    Some(BoardQuery {
        slot: Slot::Zayden,
        board,
        place,
        period,
        start: None,
        page: 1,
    })
}

fn all(key: &str, place: Place) -> Option<BoardQuery> {
    query(key, place, BoardPeriod::All)
}

/// The first day of the UTC month `months` before this one.
fn month_start(months: i32) -> Date {
    let today = TimeZone::UTC.to_datetime(Timestamp::now()).date();
    today.first_of_month().saturating_sub(months.months())
}

fn closed(key: &str, place: Place, months: i32) -> Option<BoardQuery> {
    let q = query(key, place, BoardPeriod::Month)?;
    Some(BoardQuery { start: Some(month_start(months)), ..q })
}

async fn channel(
    pool: &PgPool,
    slot: Slot,
    guild: i64,
    channel: i64,
) -> Result<(), CountingError> {
    settings::add_channel(pool, slot, guild, channel, true, BY).await.map(|_| ())
}

async fn listed(
    pool: &PgPool,
    guild: i64,
    channel: i64,
    global_listed: bool,
) -> Result<(), CountingError> {
    let patch =
        RulesPatch { global_listed: Some(global_listed), ..RulesPatch::default() };
    settings::update_rules(pool, guild, channel, patch, BY).await.map(|_| ())
}

/// Counts in a month `months_ago`; all-time totals grow by the same amount.
async fn counts(
    pool: &PgPool,
    (guild, channel): (i64, i64),
    user: i64,
    correct: i64,
    ranked: i64,
    months_ago: i32,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO counting_user_stats (channel_id, user_id, guild_id, correct, ranked)
        VALUES ($1, $2, $3, $4, $5)
        ON CONFLICT (channel_id, user_id) DO UPDATE SET
            correct = counting_user_stats.correct + EXCLUDED.correct,
            ranked = counting_user_stats.ranked + EXCLUDED.ranked",
        channel,
        user,
        guild,
        correct,
        ranked
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO counting_monthly (channel_id, month, user_id, guild_id, correct, ranked)
        VALUES ($1, (date_trunc('month', now() AT TIME ZONE 'UTC') - make_interval(months => $6))::date, $2, $3, $4, $5)",
        channel,
        user,
        guild,
        correct,
        ranked,
        months_ago
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn run_at(pool: &PgPool, channel: i64, idx: i64) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE counting_channels SET idx = $2 WHERE channel_id = $1",
        channel,
        idx
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn past_run(
    pool: &PgPool,
    (guild, channel): (i64, i64),
    reached: i64,
    days_ago: i32,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO counting_runs (channel_id, guild_id, started_at, ended_at, reached, last_value, reason)
        VALUES ($1, $2, now() - make_interval(days => $4), now() - make_interval(days => $4), $3, $3, 'wrong_number')",
        channel,
        guild,
        reached,
        days_ago
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 24 users with many ties across two channels of `HOME` and one of `AWAY`,
/// zero counts that no board may show, last month's counts and a Maria channel.
async fn seed(pool: &PgPool) -> TestResult {
    channel(pool, Slot::Zayden, 1, 10).await?;
    channel(pool, Slot::Zayden, 1, 11).await?;
    channel(pool, Slot::Zayden, 2, 20).await?;
    channel(pool, Slot::Maria, 3, 30).await?;
    for user in 1..=24 {
        counts(pool, (1, 10), user, user % 4, user % 5, 0).await?;
        if user % 3 == 0 {
            counts(pool, (1, 11), user, 2, 1, 0).await?;
        }
        if user % 6 == 0 {
            counts(pool, (1, 10), user, 5, 5, 1).await?;
        }
        if user % 7 == 0 {
            counts(pool, (2, 20), user, 3, 3, 0).await?;
        }
    }
    counts(pool, (1, 10), 90, 0, 0, 0).await?;
    counts(pool, (2, 20), 91, 4, 4, 0).await?;
    counts(pool, (3, 30), 92, 9, 9, 0).await?;
    Ok(())
}

async fn entries(
    pool: &PgPool,
    boards: &CountingBoards,
    mut q: BoardQuery,
) -> Result<Vec<Entry>, ContractError> {
    let mut entries = Vec::new();
    loop {
        let page = boards.page(pool, &q).await?;
        entries.extend(page.entries);
        if !page.has_next {
            return Ok(entries);
        }
        q.page += 1;
    }
}

/// The subject id and value of every entry.
fn rows(entries: &[Entry]) -> Vec<(u64, i64)> {
    entries
        .iter()
        .map(|entry| {
            let id = match entry.subject {
                Subject::User(id) => id.get(),
                Subject::Channel(id) => id.get(),
                Subject::Guild(id) => id.get(),
            };
            (id, entry.value)
        })
        .collect()
}

const fn shape(page: &BoardPage) -> (usize, bool) {
    (page.entries.len(), page.has_next)
}

#[test]
fn boards_follow_the_contract() {
    let boards = boards();
    let found: Vec<_> = boards
        .boards()
        .iter()
        .map(|board| (board.key, board.choice, board.label, board.ranks_users))
        .collect();

    assert_eq!(found, [
        ("counting.users", "users", "Top counters", true),
        ("counting.current", "current", "Current count", false),
        ("counting.high", "high", "High scores", false),
        ("counting.total", "total", "Total counts", false),
    ]);
    for board in boards.boards() {
        assert_eq!(board.scopes, [
            ScopeKind::Server,
            ScopeKind::Channel,
            ScopeKind::Global
        ]);
        let monthly = board.periods.contains(&BoardPeriod::Month);
        assert_eq!(monthly, board.key != "counting.current");
        assert_eq!(board.periods.first(), Some(&BoardPeriod::All));
        assert!(!board.periods.contains(&BoardPeriod::Week));
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn counting_ranks_equal_page_positions(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    let boards = boards();

    for place in [SERVER, CHANNEL, Place::Server(AWAY), Place::Global] {
        for period in [BoardPeriod::All, BoardPeriod::Month] {
            let q = query("counting.users", place, period).unwrap();
            let found = rows(&entries(&pool, &boards, q).await?);
            assert!(
                found.is_sorted_by_key(|(id, value)| (-value, *id)),
                "{place:?} {period:?} {found:?}"
            );
            assert!(found.iter().all(|(_, value)| *value > 0));

            let mut absent = 0;
            for user in (1..=24).chain(90..=93) {
                let position =
                    found.iter().zip(1..).find_map(|((id, _), position)| {
                        (*id == user).then_some(position)
                    });
                absent += usize::from(position.is_none());
                let rank = boards.rank_of(&pool, &q, UserId::new(user)).await?;
                assert_eq!(rank, position, "{place:?} {period:?} {user}");
            }
            assert_eq!(found.len() + absent, 28, "{place:?} {period:?}");
        }
    }
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn users_boards_are_scoped_by_channel_guild_slot_and_month(
    pool: PgPool,
) -> TestResult {
    seed(&pool).await?;
    let boards = boards();
    let top = async |place, period| {
        let q = query("counting.users", place, period).unwrap();
        boards.page(&pool, &q).await.map(|page| rows(&page.entries)[..2].to_vec())
    };
    let (ever, month) = (BoardPeriod::All, BoardPeriod::Month);

    assert_eq!(top(SERVER, ever).await?, [(6, 9), (18, 9)]);
    assert_eq!(top(SERVER, month).await?, [(3, 5), (15, 5)]);
    assert_eq!(top(CHANNEL, ever).await?, [(6, 7), (18, 7)]);
    assert_eq!(top(CHANNEL, month).await?, [(3, 3), (7, 3)]);
    assert_eq!(top(Place::Server(AWAY), ever).await?, [(91, 4), (7, 3)]);
    assert_eq!(top(Place::Global, ever).await?, [(24, 10), (18, 9)]);

    let maria = BoardQuery {
        slot: Slot::Maria,
        ..all("counting.users", Place::Global).unwrap()
    };
    let page = boards.page(&pool, &maria).await?;
    assert_eq!(rows(&page.entries), [(92, 9)]);
    assert_eq!(boards.rank_of(&pool, &maria, UserId::new(92)).await?, Some(1));
    assert_eq!(boards.rank_of(&pool, &maria, UserId::new(24)).await?, None);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_eleventh_counter_makes_a_next_page(pool: PgPool) -> TestResult {
    channel(&pool, Slot::Zayden, 1, 10).await?;
    for user in 1..=10 {
        counts(&pool, (1, 10), user, 1, 1, 0).await?;
    }
    let places = [SERVER, CHANNEL, Place::Global];
    for place in places {
        let q = all("counting.users", place).unwrap();
        assert_eq!(shape(&boards().page(&pool, &q).await?), (10, false));
    }

    counts(&pool, (1, 10), 11, 1, 1, 0).await?;
    for place in places {
        let q = all("counting.users", place).unwrap();
        let boards = boards();
        assert_eq!(shape(&boards.page(&pool, &q).await?), (10, true));
        let second = boards.page(&pool, &BoardQuery { page: 2, ..q }).await?;
        assert_eq!((rows(&second.entries), second.has_next), (vec![(11, 1)], false));
    }
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn channel_boards_skip_channels_without_a_count(pool: PgPool) -> TestResult {
    channel(&pool, Slot::Zayden, 1, 10).await?;
    channel(&pool, Slot::Zayden, 1, 11).await?;
    channel(&pool, Slot::Zayden, 1, 12).await?;
    channel(&pool, Slot::Zayden, 2, 20).await?;
    run_at(&pool, 11, 7).await?;
    run_at(&pool, 12, 7).await?;
    run_at(&pool, 20, 9).await?;
    counts(&pool, (1, 10), 1, 0, 0, 0).await?;
    counts(&pool, (1, 11), 1, 4, 4, 1).await?;
    counts(&pool, (1, 12), 1, 6, 6, 0).await?;
    past_run(&pool, (1, 11), 30, 0).await?;
    past_run(&pool, (1, 12), 40, 70).await?;

    let boards = boards();
    let show = async |key, place, period| {
        let q = query(key, place, period).unwrap();
        boards.page(&pool, &q).await.map(|page| page.entries)
    };
    let (ever, month) = (BoardPeriod::All, BoardPeriod::Month);

    let current = show("counting.current", SERVER, ever).await?;
    assert_eq!(rows(&current), [(11, 7), (12, 7)]);
    assert_eq!(current[0], Entry {
        subject: Subject::Channel(GenericChannelId::new(11)),
        value: 7,
        extra: Vec::new(),
        text: None,
        live: false,
    });
    assert_eq!(rows(&show("counting.current", CHANNEL, ever).await?), []);
    let total = show("counting.total", SERVER, ever).await?;
    assert_eq!(rows(&total), [(12, 6), (11, 4)]);
    let total = show("counting.total", SERVER, month).await?;
    assert_eq!(rows(&total), [(12, 6)]);

    let high = show("counting.high", SERVER, ever).await?;
    assert_eq!(rows(&high), [(12, 40), (11, 30), (11, 7), (12, 7)]);
    let live: Vec<_> = high.iter().map(|entry| entry.live).collect();
    assert_eq!(live, [false, false, true, true]);
    let high = show("counting.high", SERVER, month).await?;
    assert_eq!(rows(&high), [(11, 30), (11, 7), (12, 7)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_delisted_channel_leaves_a_cached_global_page(pool: PgPool) -> TestResult {
    channel(&pool, Slot::Zayden, 1, 10).await?;
    channel(&pool, Slot::Zayden, 2, 20).await?;
    run_at(&pool, 10, 5).await?;
    run_at(&pool, 20, 9).await?;
    counts(&pool, (1, 10), 1, 5, 5, 0).await?;
    counts(&pool, (2, 20), 2, 9, 9, 0).await?;

    let boards = boards();
    let keys = ["counting.current", "counting.high", "counting.total"];
    for key in keys {
        let page = boards.page(&pool, &all(key, Place::Global).unwrap()).await?;
        assert_eq!(rows(&page.entries), [(2, 9), (1, 5)], "{key}");
        assert_eq!(page.entries[0].subject, Subject::Guild(AWAY));
        assert_eq!(page.entries[0].live, key == "counting.high");
    }

    listed(&pool, 2, 20, false).await?;
    for key in keys {
        let page = boards.page(&pool, &all(key, Place::Global).unwrap()).await?;
        assert_eq!(rows(&page.entries), [(1, 5)], "{key}");
    }

    sqlx::query!("DELETE FROM counting_channels WHERE channel_id = 10")
        .execute(&pool)
        .await?;
    for key in keys {
        let page = boards.page(&pool, &all(key, Place::Global).unwrap()).await?;
        assert!(page.entries.is_empty(), "{key}");
    }
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_provider_reads_the_modules_page_cache(pool: PgPool) -> TestResult {
    channel(&pool, Slot::Zayden, 1, 10).await?;
    run_at(&pool, 10, 5).await?;
    listed(&pool, 1, 10, false).await?;
    let state = Arc::new(CountingState::new());
    let boards = CountingBoards::new(Arc::clone(&state));
    let q = all("counting.current", Place::Global).unwrap();
    assert_eq!(rows(&boards.page(&pool, &q).await?.entries), []);

    listed(&pool, 1, 10, true).await?;
    assert_eq!(rows(&boards.page(&pool, &q).await?.entries), []);
    state.global_pages.invalidate_all();
    assert_eq!(rows(&boards.page(&pool, &q).await?.entries), [(1, 5)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pages_past_the_end_are_served_but_not_cached(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    let state = Arc::new(CountingState::new());
    let boards = CountingBoards::new(Arc::clone(&state));
    let q = all("counting.users", Place::Global).unwrap();
    let cached = |page| {
        let key = (Slot::Zayden, Board::Users, Period::All, page);
        state.global_pages.contains_key(&key)
    };

    for page in [1, 2, 3, 4, MAX_PAGE] {
        let found = boards.page(&pool, &BoardQuery { page, ..q }).await?;
        assert_eq!(found.entries.is_empty(), page > 3, "{page}");
        assert_eq!(cached(page), page <= 3, "{page}");
    }
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unserved_counting_queries_are_errors(pool: PgPool) -> TestResult {
    let boards = boards();
    let user = UserId::new(1);
    let week = query("counting.users", SERVER, BoardPeriod::Week).unwrap();
    let month =
        query("counting.current", Place::Global, BoardPeriod::Month).unwrap();
    for q in [week, month] {
        assert!(matches!(
            boards.page(&pool, &q).await,
            Err(ContractError::UnsupportedQuery(key)) if key == q.board.key
        ));
    }
    for q in [week, all("counting.total", SERVER).unwrap()] {
        assert!(matches!(
            boards.rank_of(&pool, &q, user).await,
            Err(ContractError::UnsupportedQuery(key)) if key == q.board.key
        ));
    }

    let mut foreign: BoardDef = *week.board;
    foreign.key = "other.users";
    let foreign: &'static BoardDef = Box::leak(Box::new(foreign));
    let q = BoardQuery { board: foreign, period: BoardPeriod::All, ..week };
    assert!(matches!(
        boards.page(&pool, &q).await,
        Err(ContractError::UnsupportedQuery("other.users"))
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_closed_month_is_served_by_users_and_total(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    counts(&pool, (1, 11), 5, 8, 8, 1).await?;
    counts(&pool, (1, 10), 5, 3, 3, 2).await?;
    let boards = boards();
    let show = async |key, place, months| {
        let q = closed(key, place, months).unwrap();
        entries(&pool, &boards, q).await.map(|found| rows(&found))
    };

    let users = show("counting.users", SERVER, 1).await?;
    assert_eq!(users, [(5, 8), (6, 5), (12, 5), (18, 5), (24, 5)]);
    let q = closed("counting.users", SERVER, 1).unwrap();
    for ((user, _), position) in users.iter().zip(1..) {
        let rank = boards.rank_of(&pool, &q, UserId::new(*user)).await?;
        assert_eq!(rank, Some(position), "{user}");
    }
    assert_eq!(boards.rank_of(&pool, &q, UserId::new(1)).await?, None);

    let channel = show("counting.users", CHANNEL, 1).await?;
    assert_eq!(channel, [(6, 5), (12, 5), (18, 5), (24, 5)]);
    let q = closed("counting.users", CHANNEL, 1).unwrap();
    assert_eq!(boards.rank_of(&pool, &q, UserId::new(5)).await?, None);
    assert_eq!(boards.rank_of(&pool, &q, UserId::new(12)).await?, Some(2));

    assert_eq!(show("counting.total", SERVER, 1).await?, [(10, 20), (11, 8)]);
    assert_eq!(show("counting.total", CHANNEL, 1).await?, [(10, 20)]);
    assert_eq!(show("counting.users", SERVER, 2).await?, [(5, 3)]);
    assert_eq!(show("counting.total", SERVER, 2).await?, [(10, 3)]);
    assert_eq!(show("counting.users", Place::Server(AWAY), 1).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn other_closed_queries_are_errors(pool: PgPool) -> TestResult {
    let boards = boards();
    let user = UserId::new(1);
    let ever = BoardQuery {
        start: Some(month_start(1)),
        ..all("counting.users", SERVER).unwrap()
    };
    let queries = [
        ever,
        closed("counting.users", Place::Global, 1).unwrap(),
        closed("counting.total", Place::Global, 1).unwrap(),
        closed("counting.high", SERVER, 1).unwrap(),
        closed("counting.current", SERVER, 1).unwrap(),
    ];

    for q in queries {
        assert!(
            matches!(
                boards.page(&pool, &q).await,
                Err(ContractError::UnsupportedQuery(key)) if key == q.board.key
            ),
            "{q:?}"
        );
        assert!(
            matches!(
                boards.rank_of(&pool, &q, user).await,
                Err(ContractError::UnsupportedQuery(key)) if key == q.board.key
            ),
            "{q:?}"
        );
    }
    Ok(())
}
