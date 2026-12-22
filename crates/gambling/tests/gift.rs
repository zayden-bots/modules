use contracts::eligibility::newest_eligible;
use gambling::GamblingError;
use gambling::commands::gift::GiftManager;
use gambling::transfer::reserve;
use jiff::Timestamp;
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_app::applications::Slot;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SENDER: i64 = 1001;
const RECIPIENT: i64 = 1002;

async fn seed(pool: &PgPool) -> Result<(), sqlx::Error> {
    for id in [SENDER, RECIPIENT] {
        sqlx::query!("INSERT INTO users (id, username) VALUES ($1, 'tester')", id)
            .execute(pool)
            .await?;
        sqlx::query!(
            "INSERT INTO gambling (slot, user_id) VALUES ($1, $2)",
            Slot::Zayden.as_str(),
            id
        )
        .execute(pool)
        .await?;
    }
    Ok(())
}

fn id(raw: i64) -> Result<UserId, std::num::TryFromIntError> {
    Ok(UserId::new(u64::try_from(raw)?))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn second_claim_on_the_same_utc_day_fails(pool: PgPool) -> TestResult {
    seed(&pool).await?;

    assert!(
        GiftManager::claim(&pool, Slot::Zayden, id(SENDER)?, id(RECIPIENT)?, 10)
            .await?
    );
    assert!(
        !GiftManager::claim(&pool, Slot::Zayden, id(SENDER)?, id(RECIPIENT)?, 10)
            .await?
    );
    Ok(())
}

async fn gift_coins(pool: &PgPool, user: i64) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar!(
        "SELECT coins FROM gambling WHERE slot = 'zayden' AND user_id = $1",
        user
    )
    .fetch_optional(pool)
    .await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_refused_gift_can_be_sent_again(pool: PgPool) -> TestResult {
    const OTHER: i64 = 1003;
    seed(&pool).await?;
    sqlx::query!("INSERT INTO users (id, username) VALUES ($1, 'tester')", OTHER)
        .execute(&pool)
        .await?;
    let mut tx = pool.begin().await?;
    reserve(
        &mut tx,
        Slot::Zayden,
        id(OTHER)?,
        id(RECIPIENT)?,
        9_000,
        Timestamp::now(),
    )
    .await?;
    tx.commit().await?;
    let young = newest_eligible(Timestamp::now()) + (60_000 << 22);

    let full =
        GiftManager::claim(&pool, Slot::Zayden, id(SENDER)?, id(RECIPIENT)?, 2_500)
            .await;
    assert!(matches!(full, Err(GamblingError::ReceiveLimit { left: 1_000, .. })));
    let too_new =
        GiftManager::claim(&pool, Slot::Zayden, id(SENDER)?, id(young)?, 2_500)
            .await;
    assert!(matches!(
        too_new,
        Err(GamblingError::AccountTooNew { yours: false, .. })
    ));
    assert_eq!(gift_coins(&pool, RECIPIENT).await?, Some(1_000));

    assert!(
        GiftManager::claim(&pool, Slot::Zayden, id(SENDER)?, id(OTHER)?, 2_500)
            .await?
    );
    assert_eq!(gift_coins(&pool, OTHER).await?, Some(2_500));
    Ok(())
}
