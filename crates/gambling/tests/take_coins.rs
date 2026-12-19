use gambling::GamblingManager;
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_app::applications::Slot;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const USER: i64 = 4242;

async fn seed(pool: &PgPool, coins: i64) -> Result<(), sqlx::Error> {
    sqlx::query!("INSERT INTO users (id, username) VALUES ($1, 'tester')", USER)
        .execute(pool)
        .await?;
    sqlx::query!(
        "INSERT INTO gambling (slot, user_id, coins) VALUES ($1, $2, $3)",
        Slot::Zayden.as_str(),
        USER,
        coins
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn balance(pool: &PgPool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT coins FROM gambling WHERE slot = $1 AND user_id = $2",
        Slot::Zayden.as_str(),
        USER
    )
    .fetch_one(pool)
    .await
}

fn user() -> Result<UserId, std::num::TryFromIntError> {
    Ok(UserId::new(u64::try_from(USER)?))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn debit_succeeds_at_exact_balance(pool: PgPool) -> TestResult {
    seed(&pool, 500).await?;
    let mut conn = pool.acquire().await?;

    assert!(
        GamblingManager::take_coins(&mut conn, Slot::Zayden, user()?, 500).await?
    );
    assert_eq!(balance(&pool).await?, 0);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn debit_fails_one_over_balance(pool: PgPool) -> TestResult {
    seed(&pool, 499).await?;
    let mut conn = pool.acquire().await?;

    assert!(
        !GamblingManager::take_coins(&mut conn, Slot::Zayden, user()?, 500).await?
    );
    assert_eq!(balance(&pool).await?, 499);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn non_positive_amount_is_refused(pool: PgPool) -> TestResult {
    seed(&pool, 100).await?;
    let mut conn = pool.acquire().await?;

    for amount in [0, -5] {
        assert!(
            !GamblingManager::take_coins(&mut conn, Slot::Zayden, user()?, amount)
                .await?
        );
    }
    assert_eq!(balance(&pool).await?, 100);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn missing_row_is_false(pool: PgPool) -> TestResult {
    let mut conn = pool.acquire().await?;

    assert!(
        !GamblingManager::take_coins(&mut conn, Slot::Zayden, user()?, 10).await?
    );
    Ok(())
}
