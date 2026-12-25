mod caps;

use contracts::{
    Activity,
    ActivityEvent,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Game,
    Place,
    StatRef,
    StatSource,
    Subject,
};
use discover::attempts::{MAX_TRIES, Outcome, Solver};
use discover::{CHESS_BOARDS, CHESS_STATS, Result};
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use tokio::task::JoinSet;
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_core::as_i64;

const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);
const ANN: UserId = UserId::new(10);
const BOB: UserId = UserId::new(11);
const CHANNEL: GenericChannelId = GenericChannelId::new(5);
const PUZZLE: &str = "HEZam";

const fn solver(guild: GuildId, user: UserId) -> Solver<'static> {
    Solver { guild, slot: Slot::Zayden, user, puzzle: PUZZLE }
}

async fn submit(pool: &PgPool, solver: Solver<'_>, right: bool) -> Result<Outcome> {
    solver.submit(pool, &caps::caps(pool), CHANNEL, right).await
}

/// Submits every answer at once, each on its own connection.
async fn race(
    pool: &PgPool,
    answers: impl IntoIterator<Item = (UserId, bool)>,
) -> Result<Vec<Outcome>> {
    // Inserting the same new guild would queue the answers and hide the race.
    ensure_guild(pool, as_i64(HOME.get())).await?;
    // So would waiting for connections to open one after the other.
    let mut open = Vec::new();
    for _ in 0..pool.options().get_max_connections() {
        open.push(pool.acquire().await?);
    }
    drop(open);
    let mut tasks = JoinSet::new();
    for (user, right) in answers {
        let pool = pool.clone();
        tasks.spawn(async move { submit(&pool, solver(HOME, user), right).await });
    }
    tasks.join_all().await.into_iter().collect()
}

async fn points(
    pool: &PgPool,
    guild: GuildId,
    user: UserId,
) -> std::result::Result<i64, ContractError> {
    let mut conn = pool.acquire().await?;
    let of = StatRef { slot: Slot::Zayden, guild, stat: "discover.chess" };
    CHESS_STATS.value(&mut conn, of, user).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn wrong_answers_count_down(pool: PgPool) {
    for left in [2, 1, 0] {
        assert_eq!(
            submit(&pool, solver(HOME, ANN), false).await.unwrap(),
            Outcome::Wrong { left }
        );
    }
    let late = submit(&pool, solver(HOME, ANN), true).await.unwrap();
    assert_eq!(late, Outcome::OutOfTries);
    assert_eq!(points(&pool, HOME, ANN).await.unwrap(), 0);

    let progress = solver(HOME, ANN).progress(&pool).await.unwrap();
    assert_eq!(progress.closed(), Some(Outcome::OutOfTries));
    let away = submit(&pool, solver(AWAY, ANN), false).await.unwrap();
    assert_eq!(away, Outcome::Wrong { left: 2 });
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn answers_sent_at_once_cannot_get_a_fourth_try(pool: PgPool) {
    let outcomes = race(&pool, (0..8).map(|_| (ANN, false))).await.unwrap();
    let mut left: Vec<i16> = outcomes
        .iter()
        .filter_map(|outcome| {
            if let Outcome::Wrong { left } = outcome { Some(*left) } else { None }
        })
        .collect();
    left.sort_unstable();
    assert_eq!(left, [0, 1, 2]);
    let refused =
        outcomes.iter().filter(|outcome| **outcome == Outcome::OutOfTries).count();
    assert_eq!(refused, 5);
    let progress = solver(HOME, ANN).progress(&pool).await.unwrap();
    assert_eq!(progress.tries, MAX_TRIES);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_third_try_can_be_right(pool: PgPool) {
    submit(&pool, solver(HOME, ANN), false).await.unwrap();
    submit(&pool, solver(HOME, ANN), false).await.unwrap();
    let third = submit(&pool, solver(HOME, ANN), true).await.unwrap();
    assert_eq!(third, Outcome::Solved { first: true });
    assert_eq!(points(&pool, HOME, ANN).await.unwrap(), 3);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_one_of_several_solvers_is_first(pool: PgPool) {
    let users: Vec<UserId> = (20..26).map(UserId::new).collect();
    let outcomes =
        race(&pool, users.iter().map(|user| (*user, true))).await.unwrap();
    let firsts = outcomes
        .iter()
        .filter(|outcome| **outcome == Outcome::Solved { first: true })
        .count();
    assert_eq!(firsts, 1);
    assert!(
        outcomes.iter().all(|outcome| matches!(outcome, Outcome::Solved { .. }))
    );

    let mut earned = Vec::new();
    for user in users {
        earned.push(points(&pool, HOME, user).await.unwrap());
    }
    earned.sort_unstable();
    assert_eq!(earned, [1, 1, 1, 1, 1, 3]);

    let away = submit(&pool, solver(AWAY, ANN), true).await.unwrap();
    assert_eq!(away, Outcome::Solved { first: true });
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn solving_twice_pays_once(pool: PgPool) {
    let outcomes = race(&pool, [(ANN, true), (ANN, true)]).await.unwrap();
    assert!(outcomes.contains(&Outcome::Solved { first: true }));
    assert!(outcomes.contains(&Outcome::AlreadySolved));
    let again = submit(&pool, solver(HOME, ANN), false).await.unwrap();
    assert_eq!(again, Outcome::AlreadySolved);
    assert_eq!(points(&pool, HOME, ANN).await.unwrap(), 3);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_solve_after_looking_earns_nothing(pool: PgPool) {
    assert!(solver(HOME, ANN).mark_seen(&pool).await.unwrap());
    let progress = solver(HOME, ANN).progress(&pool).await.unwrap();
    assert!(progress.solution_seen);
    assert_eq!(progress.closed(), None);

    let ann = submit(&pool, solver(HOME, ANN), true).await.unwrap();
    assert_eq!(ann, Outcome::SolvedAfterLooking);
    assert_eq!(points(&pool, HOME, ANN).await.unwrap(), 0);

    let bob = submit(&pool, solver(HOME, BOB), true).await.unwrap();
    assert_eq!(bob, Outcome::Solved { first: true });
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn looking_in_another_server_counts_too(pool: PgPool) {
    assert!(solver(AWAY, ANN).mark_seen(&pool).await.unwrap());
    assert!(solver(HOME, ANN).progress(&pool).await.unwrap().solution_seen);
    let ann = submit(&pool, solver(HOME, ANN), true).await.unwrap();
    assert_eq!(ann, Outcome::SolvedAfterLooking);
    assert_eq!(points(&pool, HOME, ANN).await.unwrap(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn looking_after_solving_changes_nothing(pool: PgPool) {
    submit(&pool, solver(HOME, ANN), true).await.unwrap();
    assert!(!solver(HOME, ANN).mark_seen(&pool).await.unwrap());
    let progress = solver(HOME, ANN).progress(&pool).await.unwrap();
    assert!(progress.solved && !progress.solution_seen);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn points_reach_the_board(pool: PgPool) {
    submit(&pool, solver(HOME, BOB), true).await.unwrap();
    submit(&pool, solver(HOME, ANN), true).await.unwrap();
    submit(&pool, solver(AWAY, ANN), true).await.unwrap();

    let board = CHESS_BOARDS.boards().first().unwrap();
    for (place, expected) in [
        (Place::Server(HOME), [(BOB, 3), (ANN, 1)]),
        (Place::Global, [(ANN, 4), (BOB, 3)]),
    ] {
        for period in [BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month] {
            let query = BoardQuery {
                slot: Slot::Zayden,
                board,
                place,
                period,
                start: None,
                page: 1,
            };
            let page = CHESS_BOARDS.page(&pool, &query).await.unwrap();
            let entries: Vec<_> = page
                .entries
                .iter()
                .map(|entry| (entry.subject, entry.value))
                .collect();
            assert_eq!(
                entries,
                expected.map(|(user, value)| (Subject::User(user), value)),
                "{place:?} {period:?}"
            );
        }
    }
}

#[test]
fn the_activity_names_the_puzzle() {
    let event = solver(HOME, ANN).game_won(CHANNEL);
    assert_eq!(event.key, "chess:HEZam");
    assert_eq!(event.kind, Activity::GameWon(Game::Chess));
    assert_eq!((event.guild, event.user), (HOME, ANN));
    assert_eq!(event.channel, Some(CHANNEL));
    assert!(event.announce);
}

#[test]
fn replies_say_what_is_left() {
    for (outcome, text) in [
        (Outcome::Wrong { left: 2 }, "2 tries left"),
        (Outcome::Wrong { left: 1 }, "1 try left"),
        (Outcome::Wrong { left: 0 }, "last try"),
        (Outcome::Solved { first: true }, "+3 points"),
        (Outcome::Solved { first: false }, "+1 point."),
        (Outcome::SolvedAfterLooking, "no points"),
    ] {
        assert!(outcome.reply().contains(text), "{outcome:?}");
    }
}

async fn register_app(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
        VALUES (7001, 'zayden', 'default', 7001, 'zayden')"
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn queued(pool: &PgPool) -> sqlx::Result<Vec<ActivityEvent>> {
    let payloads = sqlx::query_scalar!(
        "SELECT payload FROM scheduled_tasks WHERE kind = 'activity' ORDER BY id"
    )
    .fetch_all(pool)
    .await?;
    payloads
        .into_iter()
        .map(|payload| {
            serde_json::from_value(payload)
                .map_err(|e| sqlx::Error::Decode(Box::new(e)))
        })
        .collect()
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_paid_solve_is_counted_and_queued_once(pool: PgPool) {
    register_app(&pool).await.unwrap();

    for expected in [Outcome::Solved { first: true }, Outcome::AlreadySolved] {
        let outcome = submit(&pool, solver(HOME, ANN), true).await.unwrap();
        assert_eq!(outcome, expected);
    }
    solver(HOME, BOB).mark_seen(&pool).await.unwrap();
    submit(&pool, solver(HOME, BOB), true).await.unwrap();

    assert_eq!(points(&pool, HOME, ANN).await.unwrap(), 3);
    let events = queued(&pool).await.unwrap();
    let [event] = &events[..] else { panic!("one event, got {events:?}") };
    assert_eq!((event.guild, event.user, event.slot), (HOME, ANN, Slot::Zayden));
    assert_eq!(event.key, format!("chess:{PUZZLE}"));
    assert_eq!(event.kind, Activity::GameWon(Game::Chess));
    assert_eq!(event.channel, Some(CHANNEL));
}
