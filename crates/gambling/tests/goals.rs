mod common;
#[path = "common/goals.rs"]
mod goals;
#[path = "common/wallet.rs"]
mod wallet;

use std::error::Error;
use std::time::Duration;

use common::{app, caps};
use gambling::events::{Dispatch, Event, GameEvent};
use gambling::{Advance, Draw, GamblingError, GameDelta, GoalNotice, GoalsManager};
use goals::{balance, goal, stored};
use serenity::all::{GenericChannelId, Http, HttpBuilder, Token, UserId};
use sqlx::{PgConnection, PgPool};
use tokio::time::sleep;
use wallet::{USER, raw, wallet};
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, EmojiCache};

const TOKEN: &str = "MTAw.test.token";
const CHANNEL: GenericChannelId = GenericChannelId::new(3_001);
/// Long enough for a query that isn't blocked to finish.
const WAIT: Duration = Duration::from_millis(300);

/// Nothing listens there, so every post fails.
fn unreachable(token: Token) -> Http {
    HttpBuilder::new(token)
        .proxy("http://127.0.0.1:9")
        .ratelimiter_disabled(true)
        .build()
}

fn coinflip(bet: i64, win: bool) -> Event {
    let payout = if win { bet * 2 } else { 0 };
    Event::Game(GameEvent::new("coinflip", USER, bet, payout, win))
}

async fn advance(
    conn: &mut PgConnection,
    caps: &Capabilities,
    event: &Event,
) -> gambling::Result<Advance> {
    let draw = Draw::load(&mut *conn, caps, Slot::Zayden, None, USER).await?;
    GoalsManager::advance(conn, Slot::Zayden, USER, event, &draw).await
}

/// Two events of which the second starts while the first is still uncommitted.
async fn race(
    pool: &PgPool,
    first: Event,
    second: Event,
) -> Result<(Advance, Advance), Box<dyn Error>> {
    let caps = caps(&app(pool), |_| {});

    let mut tx = pool.begin().await?;
    let one = advance(&mut tx, &caps, &first).await?;

    let late = tokio::spawn({
        let pool = pool.clone();
        async move {
            let mut tx = pool.begin().await?;
            let two = advance(&mut tx, &caps, &second).await?;
            tx.commit().await?;
            Ok::<_, GamblingError>(two)
        }
    });
    sleep(WAIT).await;
    assert!(!late.is_finished(), "the second event waits for the first");

    tx.commit().await?;
    Ok((one, late.await??))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn two_events_at_once_both_count(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "work", 0, 5).await.unwrap();

    race(&pool, Event::Work(USER), Event::Work(USER)).await.unwrap();

    assert_eq!(stored(&pool).await.unwrap(), [("work".to_owned(), 2)]);
    assert_eq!(balance(&pool).await.unwrap(), (1_000, 0));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_goal_finished_twice_at_once_pays_once(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "work", 2, 3).await.unwrap();
    goal(&pool, "gift", 0, 1).await.unwrap();

    let (one, two) =
        race(&pool, Event::Work(USER), Event::Work(USER)).await.unwrap();

    assert_eq!(one, Advance {
        completed: vec![GoalNotice {
            id: "work".to_owned(),
            title: "Work or Dig 3x times".to_owned(),
        }],
        all_done: false,
        coins: 5_000,
        gems: 0,
    });
    assert_eq!(two, Advance::default());
    assert_eq!(balance(&pool).await.unwrap(), (6_000, 0));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_set_is_drawn_once_at_the_same_time(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();

    let (first, second) =
        race(&pool, Event::Counted(USER), Event::Counted(USER)).await.unwrap();
    assert_eq!((first, second), (Advance::default(), Advance::default()));

    let drawn = stored(&pool).await.unwrap();
    assert_eq!(drawn.len(), 3);

    let caps = caps(&app(&pool), |_| {});
    let shown =
        GoalsManager::today(&pool, &caps, Slot::Zayden, None, USER).await.unwrap();
    let shown: Vec<_> =
        shown.into_iter().map(|row| (row.goal_id, row.progress)).collect();
    assert_eq!(shown, drawn, "looking at them doesn't draw again");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_older_set_is_replaced(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "work", 3, 3).await.unwrap();
    sqlx::query!("UPDATE gambling_goals SET day = day - 1")
        .execute(&pool)
        .await
        .unwrap();

    let caps = caps(&app(&pool), |_| {});
    let rows =
        GoalsManager::today(&pool, &caps, Slot::Zayden, None, USER).await.unwrap();

    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.progress == 0));
    let today = sqlx::query_scalar!(
        r#"SELECT bool_and(day = (now() AT TIME ZONE 'UTC')::date) AS "today!"
        FROM gambling_goals"#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(today);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_new_member_can_look_at_their_goals(pool: PgPool) {
    let newcomer = UserId::new(2_002);
    zayden_app::parents::ensure_user(&pool, raw(newcomer), "new").await.unwrap();

    let caps = caps(&app(&pool), |_| {});
    let rows = GoalsManager::today(&pool, &caps, Slot::Zayden, None, newcomer)
        .await
        .unwrap();

    assert_eq!(rows.len(), 3);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_loss_resets_the_stored_streak(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "win3row", 2, 3).await.unwrap();
    let caps = caps(&app(&pool), |_| {});

    for (win, expected) in [(false, 0), (true, 1)] {
        let mut tx = pool.begin().await.unwrap();
        advance(&mut tx, &caps, &coinflip(10, win)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(stored(&pool).await.unwrap(), [("win3row".to_owned(), expected)]);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_one_bet_of_the_full_size_is_all_in(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "allin", 0, 1_000).await.unwrap();
    let caps = caps(&app(&pool), |_| {});

    for (bet, coins) in [(600, 0), (600, 0), (1_000, 5_000)] {
        let mut tx = pool.begin().await.unwrap();
        let done = advance(&mut tx, &caps, &coinflip(bet, false)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(done.coins, coins, "after a bet of {bet}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_last_goal_also_pays_a_gem_once(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "gift", 1, 1).await.unwrap();
    goal(&pool, "work", 2, 3).await.unwrap();
    let caps = caps(&app(&pool), |_| {});

    for all_done in [true, false] {
        let mut tx = pool.begin().await.unwrap();
        let done = advance(&mut tx, &caps, &Event::Work(USER)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(done.all_done, all_done);
        assert_eq!(balance(&pool).await.unwrap(), (6_000, 1));
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_bet_that_fails_moves_no_goal(pool: PgPool) {
    wallet(&pool, USER, 100).await.unwrap();
    goal(&pool, "win_10", 6, 7).await.unwrap();
    let (http, emojis) =
        (unreachable(TOKEN.parse().unwrap()), EmojiCache::default());
    let caps = caps(&app(&pool), |_| {});
    let dispatch = Dispatch::new(&http, &pool, Slot::Zayden, &emojis, &caps, None);

    let result = dispatch
        .settle(CHANNEL, &GameDelta::coins(-500), &coinflip(500, true))
        .await;

    assert!(matches!(result, Err(GamblingError::TransactionConflict)));
    assert_eq!(stored(&pool).await.unwrap(), [("win_10".to_owned(), 6)]);
    assert_eq!(balance(&pool).await.unwrap(), (100, 0));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_reward_is_kept_and_shown_when_it_cannot_be_posted(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "win_10", 6, 7).await.unwrap();
    let (http, emojis) =
        (unreachable(TOKEN.parse().unwrap()), EmojiCache::default());
    let caps = caps(&app(&pool), |_| {});
    let dispatch = Dispatch::new(&http, &pool, Slot::Zayden, &emojis, &caps, None);

    let coins = dispatch
        .settle(CHANNEL, &GameDelta::coins(500), &coinflip(500, true))
        .await
        .unwrap();

    assert_eq!(coins, 6_500);
    assert_eq!(balance(&pool).await.unwrap(), (6_500, 1));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn failed_goals_do_not_fail_a_settled_game(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "win_10", 6, 7).await.unwrap();
    sqlx::query!(
        "ALTER TABLE gambling_goals ADD CONSTRAINT broken CHECK (progress < 7)"
    )
    .execute(&pool)
    .await
    .unwrap();
    let (http, emojis) =
        (unreachable(TOKEN.parse().unwrap()), EmojiCache::default());
    let caps = caps(&app(&pool), |_| {});
    let dispatch = Dispatch::new(&http, &pool, Slot::Zayden, &emojis, &caps, None);

    let coins = dispatch
        .settle(CHANNEL, &GameDelta::coins(500), &coinflip(500, true))
        .await
        .unwrap();

    assert_eq!(coins, 1_500);
    assert_eq!(balance(&pool).await.unwrap(), (1_500, 0));
}
