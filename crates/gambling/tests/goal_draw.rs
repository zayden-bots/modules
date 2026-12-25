mod common;
#[path = "common/wallet.rs"]
mod wallet;

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use common::{app, caps};
use contracts::{
    ContractError,
    LedgerStats,
    LevelReader,
    StatInfo,
    StatRef,
    StatSource,
};
use gambling::goals::GOAL_REGISTRY;
use gambling::{Draw, GamblingManager};
use serenity::all::{GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use wallet::{USER, raw, wallet};
use zayden_app::applications::Slot;
use zayden_app::stats::{self, Bump, StatDef};
use zayden_core::Capabilities;

const GUILD: GuildId = GuildId::new(1_001);
const OTHER_GUILD: GuildId = GuildId::new(1_002);

const fn info(key: &'static str) -> StatInfo {
    StatInfo { key, label: "", prefix: "", suffix: "", flag: false }
}

static TRIVIA: [StatInfo; 1] = [info("party.trivia")];
static COUNTS: [StatInfo; 1] = [info("counting.counts")];

/// Its query fails, which would abort a transaction that doesn't guard against it.
struct Broken;

#[async_trait]
impl StatSource for Broken {
    fn stats(&self) -> &'static [StatInfo] {
        &TRIVIA
    }

    async fn value(
        &self,
        _conn: &mut PgConnection,
        _of: StatRef<'_>,
        _user: UserId,
    ) -> Result<i64, ContractError> {
        Ok(0)
    }

    async fn at_least(
        &self,
        conn: &mut PgConnection,
        _of: StatRef<'_>,
        _min: i64,
        _after: i64,
        _limit: i64,
    ) -> Result<Vec<(UserId, i64)>, ContractError> {
        sqlx::query_scalar!(r#"SELECT 1 / $1::int AS "x!""#, 0)
            .fetch_one(conn)
            .await?;
        Ok(Vec::new())
    }
}

struct Level(i32);

#[async_trait]
impl LevelReader for Level {
    async fn global_level(
        &self,
        _conn: &mut PgConnection,
        _slot: Slot,
        _user: UserId,
    ) -> Result<i32, ContractError> {
        Ok(self.0)
    }

    async fn guild_level(
        &self,
        _conn: &mut PgConnection,
        _slot: Slot,
        _guild: GuildId,
        _user: UserId,
    ) -> Result<i32, ContractError> {
        Ok(0)
    }
}

/// Each call counts.
fn next_key() -> String {
    static KEYS: AtomicU64 = AtomicU64::new(0);
    format!("count:{}", KEYS.fetch_add(1, Ordering::Relaxed))
}

async fn count_once(
    pool: &PgPool,
    guild: GuildId,
    stat: &'static str,
) -> sqlx::Result<()> {
    let guild = guild.get().cast_signed();
    zayden_app::parents::ensure_guild(pool, guild).await?;
    let mut conn = pool.acquire().await?;
    stats::bump(&mut conn, Slot::Zayden, Some(guild), &next_key(), &[Bump {
        user: raw(USER),
        stat: StatDef::counter(stat),
        amount: 1,
    }])
    .await?;
    Ok(())
}

async fn available(
    pool: &PgPool,
    caps: &Capabilities,
    guild: Option<GuildId>,
) -> gambling::Result<Vec<&'static str>> {
    let mut tx = pool.begin().await?;
    let draw = Draw::load(&mut tx, caps, Slot::Zayden, guild, USER).await?;
    assert_eq!(draw.coins, 1_000, "the transaction still works");
    let mut available = draw.available;
    available.sort_unstable();
    Ok(available)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_goal_is_offered_only_where_its_stat_is_used(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    let app = app(&pool);
    let caps = caps(&app, |builder| {
        builder.offer::<dyn StatSource>("party", Arc::new(LedgerStats(&TRIVIA)));
        builder.offer::<dyn StatSource>("counting", Arc::new(LedgerStats(&COUNTS)));
    });
    let none: [&str; 0] = [];

    assert_eq!(
        available(&pool, &caps, Some(GUILD)).await.unwrap(),
        none,
        "nobody has any"
    );

    count_once(&pool, GUILD, "party.trivia").await.unwrap();
    assert_eq!(available(&pool, &caps, Some(GUILD)).await.unwrap(), ["trivia"]);
    count_once(&pool, GUILD, "counting.counts").await.unwrap();
    assert_eq!(available(&pool, &caps, Some(GUILD)).await.unwrap(), [
        "count", "trivia"
    ]);

    assert_eq!(available(&pool, &caps, Some(OTHER_GUILD)).await.unwrap(), none);
    assert_eq!(
        available(&pool, &caps, None).await.unwrap(),
        none,
        "a direct message"
    );

    app.modules
        .set(GUILD.get().cast_signed(), Slot::Zayden, "party", false)
        .await
        .unwrap();
    assert_eq!(available(&pool, &caps, Some(GUILD)).await.unwrap(), ["count"]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_stat_that_cannot_be_read_is_not_offered(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    count_once(&pool, GUILD, "counting.counts").await.unwrap();
    let caps = caps(&app(&pool), |builder| {
        builder.offer::<dyn StatSource>("party", Arc::new(Broken));
        builder.offer::<dyn StatSource>("counting", Arc::new(LedgerStats(&COUNTS)));
    });

    assert_eq!(available(&pool, &caps, Some(GUILD)).await.unwrap(), ["count"]);
}

#[test]
fn optional_goals_are_drawn_only_when_available() {
    let drawn = |available: &[&str]| -> HashSet<&'static str> {
        (0..300)
            .flat_map(|_| {
                let goals = GOAL_REGISTRY.select_daily_goal(available);
                assert_eq!(goals.len(), 3);
                goals
            })
            .map(|goal| goal.id)
            .collect()
    };

    let usual = drawn(&[]);
    assert!(!usual.contains("trivia") && !usual.contains("count"));
    let with_trivia = drawn(&["trivia"]);
    assert!(with_trivia.contains("trivia") && !with_trivia.contains("count"));
}

#[test]
fn new_goals_ask_for_a_reasonable_number() {
    for (id, range, text) in [
        ("trivia", 3..=5, "Answer 4 trivia questions"),
        ("count", 20..=40, "Count 4 numbers"),
    ] {
        let goal = GOAL_REGISTRY.get_definition(id).unwrap();
        assert!((0..100).all(|_| range.contains(&(goal.target)(&Draw::default()))));
        assert_eq!((goal.description)(4), text);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_bet_limit_follows_the_level(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    let app = app(&pool);
    let mut conn = pool.acquire().await.unwrap();

    let without = caps(&app, |_| {});
    let max = GamblingManager::max_bet(&mut conn, &without, Slot::Zayden, USER)
        .await
        .unwrap();
    assert_eq!(max, 10_000, "level 0 in a bot without levels");

    let with = caps(&app, |builder| {
        builder.offer::<dyn LevelReader>("levels", Arc::new(Level(12)));
    });
    let max = GamblingManager::max_bet(&mut conn, &with, Slot::Zayden, USER)
        .await
        .unwrap();
    assert_eq!(max, 120_000);
}
