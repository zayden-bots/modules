use std::sync::Arc;

use contracts::{ContractError, LevelUp, LevelUpListener, Reason, Wallet};
use gambling::{CoinReward, GamblingWallet};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const USER: u64 = 7_001;

async fn seed_user(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO users (id, username) VALUES ($1, 'tester')",
        7_001_i64
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn seed_coins(
    pool: &PgPool,
    slot: Slot,
    coins: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO gambling (slot, user_id, coins) VALUES ($1, $2, $3)",
        slot.as_str(),
        7_001_i64,
        coins
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn stored(pool: &PgPool, slot: Slot) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT coins FROM gambling WHERE slot = $1 AND user_id = $2",
        slot.as_str(),
        7_001_i64
    )
    .fetch_optional(pool)
    .await
}

fn wallet() -> Arc<dyn Wallet> {
    Arc::new(GamblingWallet)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn balance_is_zero_for_unknown_user(pool: PgPool) -> TestResult {
    let mut conn = pool.acquire().await?;

    let coins = wallet().balance(&mut conn, Slot::Zayden, UserId::new(USER)).await?;

    assert_eq!(coins, 0);
    assert_eq!(stored(&pool, Slot::Zayden).await?, None);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn credit_creates_and_adds(pool: PgPool) -> TestResult {
    seed_user(&pool).await?;
    let mut conn = pool.acquire().await?;
    let user = UserId::new(USER);

    wallet().credit(&mut conn, Slot::Zayden, user, 40, Reason::LevelUp).await?;
    wallet().credit(&mut conn, Slot::Zayden, user, 2, Reason::LevelUp).await?;

    assert_eq!(wallet().balance(&mut conn, Slot::Zayden, user).await?, 42);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn debit_short_returns_false_and_writes_nothing(pool: PgPool) -> TestResult {
    seed_user(&pool).await?;
    seed_coins(&pool, Slot::Zayden, 99).await?;
    let mut conn = pool.acquire().await?;

    let paid = wallet()
        .debit(&mut conn, Slot::Zayden, UserId::new(USER), 100, Reason::CountingSave)
        .await?;

    assert!(!paid);
    assert_eq!(stored(&pool, Slot::Zayden).await?, Some(99));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn debit_takes_exact_balance(pool: PgPool) -> TestResult {
    seed_user(&pool).await?;
    seed_coins(&pool, Slot::Zayden, 100).await?;
    let mut conn = pool.acquire().await?;

    let paid = wallet()
        .debit(&mut conn, Slot::Zayden, UserId::new(USER), 100, Reason::CountingSave)
        .await?;

    assert!(paid);
    assert_eq!(stored(&pool, Slot::Zayden).await?, Some(0));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn non_positive_amounts_are_invalid(pool: PgPool) -> TestResult {
    seed_user(&pool).await?;
    seed_coins(&pool, Slot::Zayden, 50).await?;
    let mut conn = pool.acquire().await?;
    let user = UserId::new(USER);

    for amount in [0, -5] {
        let credit = wallet()
            .credit(&mut conn, Slot::Zayden, user, amount, Reason::LevelUp)
            .await;
        assert!(
            matches!(credit, Err(ContractError::InvalidAmount(a)) if a == amount)
        );

        let debit = wallet()
            .debit(&mut conn, Slot::Zayden, user, amount, Reason::CountingSave)
            .await;
        assert!(
            matches!(debit, Err(ContractError::InvalidAmount(a)) if a == amount)
        );
    }

    assert_eq!(stored(&pool, Slot::Zayden).await?, Some(50));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn slots_hold_independent_wallets(pool: PgPool) -> TestResult {
    seed_user(&pool).await?;
    seed_coins(&pool, Slot::Zayden, 100).await?;
    seed_coins(&pool, Slot::Maria, 10).await?;
    let mut conn = pool.acquire().await?;
    let user = UserId::new(USER);

    assert!(
        !wallet()
            .debit(&mut conn, Slot::Maria, user, 50, Reason::CountingSave)
            .await?
    );
    assert!(
        wallet()
            .debit(&mut conn, Slot::Zayden, user, 50, Reason::CountingSave)
            .await?
    );
    wallet().credit(&mut conn, Slot::Maria, user, 5, Reason::LevelUp).await?;

    assert_eq!(wallet().balance(&mut conn, Slot::Zayden, user).await?, 50);
    assert_eq!(wallet().balance(&mut conn, Slot::Maria, user).await?, 15);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn coin_reward_pays_global_level_up(pool: PgPool) -> TestResult {
    seed_user(&pool).await?;
    let mut conn = pool.acquire().await?;
    let event = LevelUp {
        slot: Slot::Maria,
        guild: None,
        user: UserId::new(USER),
        level: 5,
    };

    CoinReward.on_level_up(&mut conn, &event).await?;

    assert_eq!(stored(&pool, Slot::Maria).await?, Some(500));
    assert_eq!(stored(&pool, Slot::Zayden).await?, None);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn coin_reward_ignores_guild_level_up(pool: PgPool) -> TestResult {
    seed_user(&pool).await?;
    let mut conn = pool.acquire().await?;
    let event = LevelUp {
        slot: Slot::Zayden,
        guild: Some(GuildId::new(1)),
        user: UserId::new(USER),
        level: 5,
    };

    CoinReward.on_level_up(&mut conn, &event).await?;

    assert_eq!(stored(&pool, Slot::Zayden).await?, None);
    Ok(())
}
