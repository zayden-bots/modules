use jiff::Timestamp;
use jiff::tz::TimeZone;
use lfg::{LfgError, PostBuilder, PostRow};
use serenity::all::{GenericChannelId, ThreadId, UserId};
use sqlx::PgPool;

const OWNER: UserId = UserId::new(1);
const OTHER: UserId = UserId::new(2);
const THREAD: u64 = 10;

async fn save_post(pool: &PgPool) -> Result<(), LfgError> {
    sqlx::query!("INSERT INTO users (id, username) VALUES ($1, 'tester')", 1)
        .execute(pool)
        .await?;

    let start = Timestamp::UNIX_EPOCH.to_zoned_datetime(TimeZone::UTC);
    let post = PostBuilder::new(OWNER, "Vault of Glass", start, "Fresh run", 6)
        .id(ThreadId::new(THREAD))
        .build();
    PostRow::save(pool, post, 1).await?;
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_the_owner_passes(pool: PgPool) {
    save_post(&pool).await.unwrap();
    let thread = GenericChannelId::new(THREAD);

    PostRow::require_owner(&pool, thread, OWNER).await.unwrap();
    let refused = PostRow::require_owner(&pool, thread, OTHER).await;

    assert!(matches!(refused, Err(LfgError::PermissionDenied(OWNER))));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn nobody_passes_without_a_post(pool: PgPool) {
    let thread = GenericChannelId::new(THREAD);

    assert!(PostRow::require_owner(&pool, thread, OWNER).await.is_err());
}
