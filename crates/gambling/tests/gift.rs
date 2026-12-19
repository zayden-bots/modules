use gambling::commands::gift::GiftManager;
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
