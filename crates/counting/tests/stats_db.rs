mod caps;

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use contracts::{ContractError, StatChange, StatListener, StatRef, StatSource};
use counting::stats::{CountingStats, notify_counts};
use counting::{CountingError, CountingModule, settings};
use serenity::all::{GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, CapabilityBuilder, Module};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const COUNTS: &str = "counting.counts";
const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);

async fn channel(
    pool: &PgPool,
    slot: Slot,
    guild: i64,
    channel: i64,
) -> Result<(), CountingError> {
    settings::add_channel(pool, slot, guild, channel, true).await.map(|_| ())
}

async fn correct(
    pool: &PgPool,
    (guild, channel): (i64, i64),
    user: i64,
    correct: i64,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO counting_user_stats (channel_id, user_id, guild_id, correct)
        VALUES ($1, $2, $3, $4)",
        channel,
        user,
        guild,
        correct
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Two Zayden channels and a Maria one in `HOME`, one Zayden channel in `AWAY`.
async fn seed(pool: &PgPool) -> TestResult {
    channel(pool, Slot::Zayden, 1, 10).await?;
    channel(pool, Slot::Zayden, 1, 11).await?;
    channel(pool, Slot::Maria, 1, 12).await?;
    channel(pool, Slot::Zayden, 2, 20).await?;
    correct(pool, (1, 10), 7, 4).await?;
    correct(pool, (1, 11), 7, 6).await?;
    correct(pool, (1, 12), 7, 100).await?;
    correct(pool, (2, 20), 7, 1000).await?;
    correct(pool, (1, 10), 5, 9).await?;
    correct(pool, (1, 10), 8, 2).await?;
    correct(pool, (1, 11), 8, 2).await?;
    correct(pool, (1, 10), 9, 30).await?;
    Ok(())
}

const fn of(slot: Slot, guild: GuildId) -> StatRef<'static> {
    StatRef { slot, guild, stat: COUNTS }
}

async fn value(
    conn: &mut PgConnection,
    at: StatRef<'_>,
    user: u64,
) -> Result<i64, ContractError> {
    CountingStats.value(conn, at, UserId::new(user)).await
}

async fn page(
    conn: &mut PgConnection,
    at: StatRef<'_>,
    min: i64,
    after: i64,
    limit: i64,
) -> Result<Vec<(u64, i64)>, ContractError> {
    let rows = CountingStats.at_least(conn, at, min, after, limit).await?;
    Ok(rows.into_iter().map(|(user, value)| (user.get(), value)).collect())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn counts_add_up_per_guild_and_slot(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    let mut conn = pool.acquire().await?;

    assert_eq!(value(&mut conn, of(Slot::Zayden, HOME), 7).await?, 10);
    assert_eq!(value(&mut conn, of(Slot::Maria, HOME), 7).await?, 100);
    assert_eq!(value(&mut conn, of(Slot::Zayden, AWAY), 7).await?, 1000);
    assert_eq!(value(&mut conn, of(Slot::Zayden, AWAY), 5).await?, 0);
    let other = StatRef { stat: "levels.level", ..of(Slot::Zayden, HOME) };
    assert_eq!(value(&mut conn, other, 7).await?, 0);
    assert_eq!(page(&mut conn, other, 0, 0, 10).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn members_at_a_count_are_paged_by_user_id(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    let mut conn = pool.acquire().await?;
    let home = of(Slot::Zayden, HOME);

    assert_eq!(page(&mut conn, home, 9, 0, 2).await?, [(5, 9), (7, 10)]);
    assert_eq!(page(&mut conn, home, 9, 7, 2).await?, [(9, 30)]);
    assert_eq!(page(&mut conn, home, 9, 9, 2).await?, []);
    assert_eq!(page(&mut conn, home, 4, 7, 1).await?, [(8, 4)]);
    assert_eq!(page(&mut conn, of(Slot::Maria, HOME), 9, 0, 10).await?, [(7, 100)]);
    assert_eq!(page(&mut conn, of(Slot::Zayden, AWAY), 9, 0, 10).await?, [(
        7, 1000
    )]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_module_offers_the_counts_stat(pool: PgPool) -> TestResult {
    let mut builder = CapabilityBuilder::new();
    CountingModule::new().provide(&mut builder);
    let caps = builder.build(caps::app(&pool));

    let infos: Vec<_> = caps
        .offered::<dyn StatSource>()
        .iter()
        .flat_map(|(module, source)| {
            source
                .stats()
                .iter()
                .map(move |info| (*module, info.key, info.describe(3)))
        })
        .collect();

    assert_eq!(infos, [("counting", COUNTS, "3 counts".to_owned())]);
    Ok(())
}

struct Listener {
    stat: &'static str,
    heard: Mutex<Vec<StatChange>>,
}

impl Listener {
    fn new(stat: &'static str) -> Arc<Self> {
        Arc::new(Self { stat, heard: Mutex::default() })
    }

    fn heard(&self) -> Vec<StatChange> {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[async_trait]
impl StatListener for Listener {
    async fn watches(&self, _slot: Slot, _guild: GuildId, stat: &str) -> bool {
        stat == self.stat
    }

    async fn on_stat(
        &self,
        _conn: &mut PgConnection,
        ev: &StatChange,
    ) -> Result<(), ContractError> {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner).push(ev.clone());
        Ok(())
    }
}

fn listening(pool: &PgPool, listener: &Arc<Listener>) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    let listener: Arc<dyn StatListener> = Arc::<Listener>::clone(listener);
    builder.offer::<dyn StatListener>("milestones", listener);
    builder.build(caps::app(pool))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_listener_gets_the_current_total(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    let listener = Listener::new(COUNTS);
    let caps = listening(&pool, &listener);
    let user = UserId::new(7);

    notify_counts(&pool, &caps, Slot::Zayden, HOME, user).await?;
    sqlx::query!(
        "UPDATE counting_user_stats SET correct = correct + 1
        WHERE channel_id = 10 AND user_id = 7"
    )
    .execute(&pool)
    .await?;
    notify_counts(&pool, &caps, Slot::Zayden, HOME, user).await?;

    let change = |value| StatChange {
        slot: Slot::Zayden,
        guild: HOME,
        user,
        stat: COUNTS.to_owned(),
        value,
    };
    assert_eq!(listener.heard(), [change(10), change(11)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn nothing_is_sent_when_no_listener_wants_counts(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    let listener = Listener::new("levels.level");
    let caps = listening(&pool, &listener);

    notify_counts(&pool, &caps, Slot::Zayden, HOME, UserId::new(7)).await?;

    assert_eq!(listener.heard(), []);
    Ok(())
}
