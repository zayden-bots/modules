use std::sync::atomic::{AtomicU64, Ordering};

use contracts::eligibility::newest_eligible;
use contracts::{BoardPeriod, ClosedPeriod, PeriodClose, ResultLine, Results};
use gambling::close::pay_weekly_gems;
use gambling::{HIGHERLOWER, WeeklyGems};
use jiff::Timestamp;
use jiff::civil::date;
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::stats::{Bump, bump_at};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A Wednesday in the week that starts on 2 March.
const THEN: &str = "2026-03-04T12:00:00Z";
const WEEK: ClosedPeriod = ClosedPeriod {
    slot: Slot::Zayden,
    period: BoardPeriod::Week,
    start: date(2026, 3, 2),
    latest: true,
    bot: UserId::new(999),
};

/// Each call counts.
fn next_key() -> String {
    static KEYS: AtomicU64 = AtomicU64::new(0);
    format!("game:{}", KEYS.fetch_add(1, Ordering::Relaxed))
}

async fn score(
    pool: &PgPool,
    slot: Slot,
    user: i64,
    score: i64,
    at: &str,
) -> TestResult {
    sqlx::query!(
        "INSERT INTO users (id, username) VALUES ($1, 'tester') ON CONFLICT DO NOTHING",
        user
    )
    .execute(pool)
    .await?;
    let mut conn = pool.acquire().await?;
    let bump = Bump { user, stat: HIGHERLOWER, amount: score };
    bump_at(&mut conn, slot, None, &next_key(), &[bump], at.parse()?).await?;
    Ok(())
}

async fn gems(pool: &PgPool) -> sqlx::Result<Vec<(String, i64, i64)>> {
    let rows = sqlx::query!(
        "SELECT slot, user_id, gems FROM gambling WHERE gems > 0 ORDER BY slot, user_id"
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.slot, row.user_id, row.gems)).collect())
}

async fn pay(pool: &PgPool) -> Result<Option<Results>, Box<dyn std::error::Error>> {
    let mut tx = pool.begin().await?;
    let results = pay_weekly_gems(&mut tx, &WEEK, Timestamp::now()).await?;
    tx.commit().await?;
    Ok(results)
}

fn winners(results: &Results) -> Vec<(u64, i64)> {
    results.lines.iter().map(|line| (line.user.get(), line.value)).collect()
}

fn line(user: u64, value: i64, text: &str) -> ResultLine {
    ResultLine { user: UserId::new(user), value, text: text.to_owned() }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pays_three_two_one_in_board_order(pool: PgPool) -> TestResult {
    score(&pool, Slot::Zayden, 30, 1_200, THEN).await?;
    score(&pool, Slot::Zayden, 20, 12, THEN).await?;
    score(&pool, Slot::Zayden, 10, 12, "2026-03-04T12:00:01Z").await?;
    score(&pool, Slot::Zayden, 40, 5, THEN).await?;

    assert_eq!(
        pay(&pool).await?,
        Some(Results {
            title: "Weekly Higher or Lower".to_owned(),
            lines: vec![
                line(30, 1_200, "won 3 💎 with a score of 1,200"),
                line(20, 12, "won 2 💎 with a score of 12"),
                line(10, 12, "won 1 💎 with a score of 12"),
            ],
            note: None,
        })
    );
    assert_eq!(gems(&pool).await?, [
        ("zayden".to_owned(), 10, 1),
        ("zayden".to_owned(), 20, 2),
        ("zayden".to_owned(), 30, 3),
    ]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_young_account_is_skipped_for_the_next_one(pool: PgPool) -> TestResult {
    let young = newest_eligible(Timestamp::now()) + (60_000 << 22);
    score(&pool, Slot::Zayden, young, 100, THEN).await?;
    for (user, value) in [(1, 30), (2, 20), (3, 10)] {
        score(&pool, Slot::Zayden, user, value, THEN).await?;
    }

    let results = pay(&pool).await?.ok_or("no results")?;

    assert_eq!(winners(&results), [(1, 30), (2, 20), (3, 10)]);
    assert_eq!(gems(&pool).await?.len(), 3);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_empty_week_pays_nothing(pool: PgPool) -> TestResult {
    score(&pool, Slot::Zayden, 1, 30, "2026-03-11T12:00:00Z").await?;

    assert_eq!(pay(&pool).await?, None);
    assert_eq!(gems(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_the_given_week_and_slot_are_paid(pool: PgPool) -> TestResult {
    score(&pool, Slot::Zayden, 1, 30, "2026-03-01T23:59:59Z").await?;
    score(&pool, Slot::Zayden, 2, 20, THEN).await?;
    score(&pool, Slot::Zayden, 3, 40, "2026-03-09T00:00:00Z").await?;
    score(&pool, Slot::Maria, 4, 50, THEN).await?;

    let results = pay(&pool).await?.ok_or("no results")?;

    assert_eq!(winners(&results), [(2, 20)]);
    assert_eq!(gems(&pool).await?, [("zayden".to_owned(), 2, 3)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_provider_pays_the_closed_week(pool: PgPool) -> TestResult {
    score(&pool, Slot::Zayden, 1, 30, THEN).await?;
    let provider: &dyn PeriodClose = &WeeklyGems;

    let mut tx = pool.begin().await?;
    let results = provider.close(&mut tx, &WEEK).await?.ok_or("no results")?;
    tx.commit().await?;

    assert_eq!(
        (provider.key(), provider.period()),
        ("gambling.weekly_gems", BoardPeriod::Week)
    );
    assert_eq!(winners(&results), [(1, 30)]);
    Ok(())
}
