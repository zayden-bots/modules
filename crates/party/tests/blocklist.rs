use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use party::Rating;
use party::action::{Gif, first_unblocked};
use party::blocklist::{GifReport, is_blocked, report};
use sqlx::PgPool;

fn gif(url: &str) -> Gif {
    Gif { url: url.to_owned(), credit: String::new() }
}

async fn run(script: Vec<Option<Gif>>, blocked: &[&str]) -> (Option<Gif>, usize) {
    let blocked: HashSet<&str> = blocked.iter().copied().collect();
    let calls = AtomicUsize::new(0);
    let result = first_unblocked(
        |attempt| {
            calls.fetch_add(1, Ordering::Relaxed);
            let next = script.get(attempt).cloned().flatten();
            async move { next }
        },
        |url| {
            let hit = blocked.contains(url.as_str());
            async move { hit }
        },
    )
    .await;
    (result, calls.into_inner())
}

#[tokio::test]
async fn first_unblocked_returns_first_clean() {
    let (result, calls) = run(vec![Some(gif("https://a"))], &[]).await;
    assert_eq!(result, Some(gif("https://a")));
    assert_eq!(calls, 1);
}

#[tokio::test]
async fn blocked_first_then_clean_second() {
    let script = vec![Some(gif("https://a")), Some(gif("https://b"))];
    let (result, calls) = run(script, &["https://a"]).await;
    assert_eq!(result, Some(gif("https://b")));
    assert_eq!(calls, 2);
}

#[tokio::test]
async fn all_blocked_returns_none_after_three_fetches() {
    let script =
        vec![Some(gif("https://a")), Some(gif("https://b")), Some(gif("https://c"))];
    let (result, calls) =
        run(script, &["https://a", "https://b", "https://c"]).await;
    assert_eq!(result, None);
    assert_eq!(calls, 3);
}

#[tokio::test]
async fn fetch_failures_count_as_attempts() {
    let (result, calls) = run(vec![None, None, Some(gif("https://a"))], &[]).await;
    assert_eq!(result, Some(gif("https://a")));
    assert_eq!(calls, 3);

    let script = vec![None, None, None, Some(gif("https://a"))];
    let (result, calls) = run(script, &[]).await;
    assert_eq!(result, None);
    assert_eq!(calls, 3);
}

const fn adult_report(url: &str, reported_by: i64) -> GifReport<'_> {
    GifReport {
        url,
        rating: Rating::Adult,
        reason: None,
        reported_by: Some(reported_by),
        guild_id: Some(7),
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn report_is_idempotent(pool: PgPool) {
    let url = "https://example.com/a.gif";
    assert!(report(&pool, adult_report(url, 1)).await.unwrap());
    assert!(!report(&pool, adult_report(url, 2)).await.unwrap());

    let row = sqlx::query!(
        r#"SELECT count(*) AS "count!", min(reported_by) AS reported_by,
                  bool_or(reviewed) AS reviewed, min(rating) AS rating
           FROM party_gif_blocklist"#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row.count, 1);
    assert_eq!(row.reported_by, Some(1));
    assert_eq!(row.reviewed, Some(false));
    assert_eq!(row.rating.as_deref(), Some("adult"));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn is_blocked_after_report(pool: PgPool) {
    let url = "https://example.com/a.gif";
    assert!(!is_blocked(&pool, url).await.unwrap());
    report(&pool, adult_report(url, 1)).await.unwrap();
    assert!(is_blocked(&pool, url).await.unwrap());
    assert!(!is_blocked(&pool, "https://example.com/b.gif").await.unwrap());
}
