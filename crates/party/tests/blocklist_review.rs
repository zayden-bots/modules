use party::Rating;
use party::blocklist::{self, GifReport};
use sqlx::PgPool;

async fn report(pool: &PgPool, url: &str) -> party::Result<bool> {
    let report = GifReport {
        url,
        rating: Rating::Adult,
        reason: Some("bad"),
        reported_by: Some(3),
        guild_id: Some(4),
    };
    blocklist::report(pool, report).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn list_pending_is_unreviewed_and_oldest_first(pool: PgPool) {
    assert!(report(&pool, "https://x/a").await.unwrap());
    assert!(report(&pool, "https://x/b").await.unwrap());
    assert!(report(&pool, "https://x/c").await.unwrap());
    assert!(blocklist::confirm(&pool, "https://x/a").await.unwrap());

    let pending = blocklist::list_pending(&pool, 10, 0).await.unwrap();
    let urls: Vec<&str> = pending.iter().map(|r| r.url.as_str()).collect();
    assert_eq!(urls, ["https://x/b", "https://x/c"]);
    assert_eq!(pending[0].rating, Rating::Adult);
    assert_eq!(pending[0].reason.as_deref(), Some("bad"));
    assert_eq!(pending[0].reported_by, Some(3));
    assert_eq!(pending[0].guild_id, Some(4));

    let page = blocklist::list_pending(&pool, 1, 1).await.unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].url, "https://x/c");
    assert_eq!(blocklist::pending_count(&pool).await.unwrap(), 2);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn confirm_is_true_once_and_stays_blocked(pool: PgPool) {
    assert!(report(&pool, "https://x/a").await.unwrap());

    assert!(blocklist::confirm(&pool, "https://x/a").await.unwrap());
    assert!(!blocklist::confirm(&pool, "https://x/a").await.unwrap());
    assert!(blocklist::is_blocked(&pool, "https://x/a").await.unwrap());
    assert_eq!(blocklist::pending_count(&pool).await.unwrap(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unblock_deletes_and_is_false_for_unknown(pool: PgPool) {
    assert!(report(&pool, "https://x/a").await.unwrap());

    assert!(blocklist::unblock(&pool, "https://x/a").await.unwrap());
    assert!(!blocklist::is_blocked(&pool, "https://x/a").await.unwrap());
    assert!(!blocklist::unblock(&pool, "https://x/nope").await.unwrap());
}
