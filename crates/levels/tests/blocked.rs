use levels::LevelsError;
use levels::blocked::{self, MAX_BLOCKED_CHANNELS};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const GUILD: i64 = 1;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_list_remove_round_trip(pool: PgPool) -> Result<(), LevelsError> {
    assert!(blocked::add(&pool, GUILD, 20, BY).await?);
    assert!(blocked::add(&pool, GUILD, 10, BY).await?);

    assert_eq!(blocked::list(&pool, GUILD).await?, vec![10, 20]);

    assert!(blocked::remove(&pool, GUILD, 10, BY).await?);
    assert!(!blocked::remove(&pool, GUILD, 10, BY).await?);
    assert_eq!(blocked::list(&pool, GUILD).await?, vec![20]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn duplicate_add_returns_false(pool: PgPool) -> Result<(), LevelsError> {
    assert!(blocked::add(&pool, GUILD, 5, BY).await?);
    assert!(!blocked::add(&pool, GUILD, 5, BY).await?);
    assert_eq!(blocked::list(&pool, GUILD).await?, vec![5]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn cap_is_enforced_but_duplicates_still_return_false(
    pool: PgPool,
) -> Result<(), LevelsError> {
    for channel in 1..=MAX_BLOCKED_CHANNELS {
        assert!(blocked::add(&pool, GUILD, channel, BY).await?);
    }

    let overflow = blocked::add(&pool, GUILD, MAX_BLOCKED_CHANNELS + 1, BY).await;
    assert!(matches!(overflow, Err(LevelsError::BlockedChannelsFull)));

    assert!(!blocked::add(&pool, GUILD, 1, BY).await?);
    assert_eq!(
        blocked::list(&pool, GUILD).await?.len(),
        usize::try_from(MAX_BLOCKED_CHANNELS).unwrap_or(usize::MAX)
    );
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn guilds_are_independent(pool: PgPool) -> Result<(), LevelsError> {
    assert!(blocked::add(&pool, GUILD, 7, BY).await?);
    assert!(blocked::add(&pool, 2, 7, BY).await?);
    assert!(blocked::remove(&pool, GUILD, 7, BY).await?);
    assert_eq!(blocked::list(&pool, 2).await?, vec![7]);
    Ok(())
}
