mod caps;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use arcade::activity::game_won;
use arcade::{Game, scores};
use async_trait::async_trait;
use contracts::{ActivityEvent, ContractError, StatChange, StatListener};
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, CapabilityBuilder};

const GUILD: GuildId = GuildId::new(1);
const USER: UserId = UserId::new(10);

#[derive(Default)]
struct Spy {
    seen: Mutex<Vec<StatChange>>,
}

impl Spy {
    fn seen(&self) -> Vec<(String, i64)> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|change| (change.stat.clone(), change.value))
            .collect()
    }
}

#[async_trait]
impl StatListener for Spy {
    async fn watches(&self, _slot: Slot, _guild: GuildId, _stat: &str) -> bool {
        true
    }

    async fn on_stat(
        &self,
        _conn: &mut PgConnection,
        ev: &StatChange,
    ) -> Result<(), ContractError> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).push(ev.clone());
        Ok(())
    }
}

/// Fails on a database error, which would poison the transaction without a
/// savepoint.
struct Failing;

#[async_trait]
impl StatListener for Failing {
    async fn watches(&self, _slot: Slot, _guild: GuildId, _stat: &str) -> bool {
        true
    }

    async fn on_stat(
        &self,
        conn: &mut PgConnection,
        _ev: &StatChange,
    ) -> Result<(), ContractError> {
        sqlx::query_scalar!(r#"SELECT 1 / $1::int AS "n!""#, 0)
            .fetch_one(conn)
            .await?;
        Ok(())
    }
}

fn listening(pool: &PgPool, listener: Arc<dyn StatListener>) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    builder.offer::<dyn StatListener>("spy", listener);
    builder.build(caps::app(pool))
}

async fn award(
    pool: &PgPool,
    caps: &Capabilities,
    points: i32,
) -> arcade::Result<()> {
    let won = win(Slot::Zayden, GUILD, USER);
    scores::award(pool, caps, &won, Game::Hangman, points).await
}

/// A game of its own for every call.
fn win(slot: Slot, guild: GuildId, user: UserId) -> ActivityEvent {
    static GAMES: AtomicU64 = AtomicU64::new(1);
    let game = GAMES.fetch_add(1, Ordering::Relaxed);
    game_won(guild, slot, user, GenericChannelId::new(3), game)
}

/// The value in every period, as `(period, value)`.
async fn stat(pool: &PgPool, key: &str) -> sqlx::Result<Vec<(String, i64)>> {
    let rows = sqlx::query!(
        "SELECT period, value FROM stat_values
        WHERE stat = $1 AND slot = 'zayden' AND guild_id = $2 AND user_id = $3
        ORDER BY period",
        key,
        GUILD.get().cast_signed(),
        USER.get().cast_signed()
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.period, row.value)).collect())
}

fn every_period(value: i64) -> [(String, i64); 3] {
    ["all", "month", "week"].map(|period| (period.to_owned(), value))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn award_adds_to_the_total_and_keeps_the_best(pool: PgPool) {
    let caps = caps::caps(&pool);
    for points in [3, 2, 0] {
        award(&pool, &caps, points).await.unwrap();
    }

    assert_eq!(stat(&pool, "arcade.hangman").await.unwrap(), every_period(6));
    assert_eq!(stat(&pool, "arcade.hangman.best").await.unwrap(), every_period(3));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_failing_listener_leaves_the_score(pool: PgPool) {
    let caps = listening(&pool, Arc::new(Failing));
    award(&pool, &caps, 3).await.unwrap();

    assert_eq!(stat(&pool, "arcade.hangman").await.unwrap(), every_period(3));
    assert_eq!(stat(&pool, "arcade.hangman.best").await.unwrap(), every_period(3));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_watching_listener_sees_the_new_total(pool: PgPool) {
    let spy = Arc::new(Spy::default());
    let caps = listening(&pool, Arc::<Spy>::clone(&spy));
    award(&pool, &caps, 3).await.unwrap();
    award(&pool, &caps, 2).await.unwrap();

    let expected = [
        ("arcade.hangman", 3),
        ("arcade.hangman.best", 3),
        ("arcade.hangman", 5),
        ("arcade.hangman.best", 3),
    ]
    .map(|(stat, value)| (stat.to_owned(), value));
    assert_eq!(spy.seen(), expected);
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
async fn a_win_is_counted_and_queued_once(pool: PgPool) {
    register_app(&pool).await.unwrap();
    let caps = caps::caps(&pool);
    let won = win(Slot::Zayden, GUILD, USER);

    for _ in 0..2 {
        scores::award(&pool, &caps, &won, Game::Hangman, 3).await.unwrap();
    }

    assert_eq!(stat(&pool, "arcade.hangman").await.unwrap(), every_period(3));
    assert_eq!(queued(&pool).await.unwrap(), [won]);
}
