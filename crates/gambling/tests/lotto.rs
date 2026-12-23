use std::time::Duration;

use contracts::eligibility::newest_eligible;
use contracts::{BoardPeriod, ClosedPeriod, PeriodClose, ResultLine, Results};
use gambling::close::{draw_lotto, next_draw};
use gambling::shop::LOTTO_TICKET;
use gambling::{LottoDraw, LottoManager, LottoRow, select_winners};
use jiff::Timestamp;
use jiff::civil::date;
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_app::applications::Slot;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The three prize tiers the weekly draw pays out, mirroring `draw_lotto`.
/// Whole percent of the jackpot.
const PRIZE_SHARE: &[i64] = &[50, 30, 20];
const BOT: u64 = 999;
const WEEK: ClosedPeriod = ClosedPeriod {
    slot: Slot::Zayden,
    period: BoardPeriod::Week,
    start: date(2026, 3, 2),
    latest: true,
    bot: UserId::new(BOT),
};

const fn row(user_id: i64, quantity: i64) -> LottoRow {
    LottoRow { user_id, coins: 0, quantity: Some(quantity) }
}

/// DS-6 regression: with exactly as many participants as prize tiers, the final
/// pick empties the pool. The buggy code rebuilt `WeightedIndex` *after* that
/// last removal, hitting `WeightedIndex::new([])` -> `Err` and rolling the whole
/// draw back so nobody was paid. `select_winners` must instead return all three
/// winners.
#[test]
fn draws_all_winners_at_exactly_prize_tier_count() {
    let rows = vec![row(1, 5), row(2, 3), row(3, 2)];

    let jackpot = 1_000_000;
    let winners = select_winners(rows, PRIZE_SHARE, jackpot)
        .expect("a 3-participant draw must not roll back (DS-6)");

    assert_eq!(winners.len(), PRIZE_SHARE.len());

    // Each of the three participants wins exactly one tier (no double-wins).
    let mut ids: Vec<u64> = winners.iter().map(|(id, _)| id.get()).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec![1, 2, 3]);

    // Payouts are the jackpot split across the tiers, order-independent.
    let mut payouts: Vec<i64> = winners.iter().map(|(_, p)| *p).collect();
    payouts.sort_unstable();
    assert_eq!(payouts, vec![200_000, 300_000, 500_000]);
}

/// More participants than tiers still pays exactly one winner per tier.
#[test]
fn draws_one_winner_per_tier_with_surplus_participants() {
    let rows = vec![row(1, 5), row(2, 4), row(3, 3), row(4, 2), row(5, 1)];

    let winners =
        select_winners(rows, PRIZE_SHARE, 1_000_000).expect("surplus draw succeeds");

    assert_eq!(winners.len(), PRIZE_SHARE.len());

    let mut ids: Vec<u64> = winners.iter().map(|(id, _)| id.get()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), PRIZE_SHARE.len(), "winners must be distinct");
}

/// An account a minute too young to win.
fn young() -> i64 {
    newest_eligible(Timestamp::now()) + (60_000 << 22)
}

async fn holder(
    pool: &PgPool,
    slot: Slot,
    user: i64,
    tickets: i64,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO users (id, username) VALUES ($1, 'tester') ON CONFLICT DO NOTHING",
        user
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO gambling (slot, user_id, coins) VALUES ($1, $2, 0)",
        slot.as_str(),
        user
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO gambling_inventory (slot, user_id, item_id, quantity)
        VALUES ($1, $2, $3, $4)",
        slot.as_str(),
        user,
        LOTTO_TICKET.id,
        tickets
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn tickets(pool: &PgPool) -> sqlx::Result<Vec<(String, i64, i64)>> {
    let rows = sqlx::query!(
        "SELECT slot, user_id, quantity FROM gambling_inventory
        WHERE item_id = $1 ORDER BY slot, user_id",
        LOTTO_TICKET.id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.slot, row.user_id, row.quantity)).collect())
}

async fn coins(pool: &PgPool, user: u64) -> Result<i64, Box<dyn std::error::Error>> {
    let coins = sqlx::query_scalar!(
        "SELECT coins FROM gambling WHERE slot = 'zayden' AND user_id = $1",
        i64::try_from(user)?
    )
    .fetch_one(pool)
    .await?;
    Ok(coins)
}

async fn draw(pool: &PgPool) -> Result<Option<Results>, Box<dyn std::error::Error>> {
    let mut tx = pool.begin().await?;
    let results = draw_lotto(&mut tx, &WEEK, Timestamp::now()).await?;
    tx.commit().await?;
    Ok(results)
}

/// Every line pays its winner's wallet, and the winners are distinct.
async fn check_paid(
    pool: &PgPool,
    results: &Results,
    payouts: [i64; 3],
) -> TestResult {
    let values: Vec<i64> = results.lines.iter().map(|line| line.value).collect();
    assert_eq!(values, payouts);
    let mut winners = Vec::new();
    for ResultLine { user, value, .. } in &results.lines {
        assert_eq!(coins(pool, user.get()).await?, *value);
        winners.push(user.get());
    }
    winners.sort_unstable();
    winners.dedup();
    assert_eq!(winners.len(), 3);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pays_the_three_shares_and_deletes_the_tickets(pool: PgPool) -> TestResult {
    for (user, bought) in [(1, 500), (2, 400), (3, 300)] {
        holder(&pool, Slot::Zayden, user, bought).await?;
    }
    holder(&pool, Slot::Maria, 1, 7).await?;

    let results = draw(&pool).await?.ok_or("no results")?;

    assert_eq!(results.title, "Lottery");
    assert_eq!(
        results.note.as_deref(),
        Some("1,200 tickets, jackpot 6,000,000 coins")
    );
    let texts: Vec<_> =
        results.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts, [
        "won 3,000,000 coins",
        "won 1,800,000 coins",
        "won 1,200,000 coins",
    ]);
    check_paid(&pool, &results, [3_000_000, 1_800_000, 1_200_000]).await?;
    assert_eq!(tickets(&pool).await?, [("maria".to_owned(), 1, 7)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn young_accounts_keep_their_tickets_and_do_not_count(
    pool: PgPool,
) -> TestResult {
    let young = young();
    for user in [1, 2, 3] {
        holder(&pool, Slot::Zayden, user, 100).await?;
    }
    holder(&pool, Slot::Zayden, young, 10_000).await?;

    let mut conn = pool.acquire().await?;
    let shown = LottoManager::total_tickets(
        &mut conn,
        Slot::Zayden,
        newest_eligible(Timestamp::now()),
        WEEK.bot,
    )
    .await?;
    assert_eq!(shown, 300);

    let results = draw(&pool).await?.ok_or("no results")?;

    check_paid(&pool, &results, [750_000, 450_000, 300_000]).await?;
    assert_eq!(tickets(&pool).await?, [("zayden".to_owned(), young, 10_000)]);
    assert_eq!(coins(&pool, u64::try_from(young)?).await?, 0);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_bots_tickets_count_but_never_win(pool: PgPool) -> TestResult {
    let bot = young();
    let week = ClosedPeriod { bot: UserId::new(u64::try_from(bot)?), ..WEEK };
    for user in [1, 2, 3] {
        holder(&pool, Slot::Zayden, user, 1).await?;
    }
    holder(&pool, Slot::Zayden, bot, 997).await?;

    let mut tx = pool.begin().await?;
    let results = LottoDraw.close(&mut tx, &week).await?.ok_or("no results")?;
    tx.commit().await?;

    assert_eq!(
        results.note.as_deref(),
        Some("1,000 tickets, jackpot 5,000,000 coins")
    );
    check_paid(&pool, &results, [2_500_000, 1_500_000, 1_000_000]).await?;
    assert!(results.lines.iter().all(|line| line.user != week.bot));
    assert_eq!(coins(&pool, week.bot.get()).await?, 0);
    assert_eq!(tickets(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn two_players_change_nothing(pool: PgPool) -> TestResult {
    let bot = i64::try_from(BOT)?;
    for user in [1, 2, bot, young()] {
        holder(&pool, Slot::Zayden, user, 5).await?;
    }
    let before = tickets(&pool).await?;

    assert_eq!(draw(&pool).await?, None);
    assert_eq!(tickets(&pool).await?, before);
    assert_eq!(coins(&pool, 1).await?, 0);
    assert_eq!(
        (LottoDraw.key(), LottoDraw.period()),
        ("gambling.lotto", BoardPeriod::Week)
    );
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_missed_week_leaves_the_tickets_to_the_latest(pool: PgPool) -> TestResult {
    for user in [1, 2, 3] {
        holder(&pool, Slot::Zayden, user, 100).await?;
    }
    let before = tickets(&pool).await?;
    let missed = ClosedPeriod { start: date(2026, 2, 23), latest: false, ..WEEK };

    let mut tx = pool.begin().await?;
    assert_eq!(LottoDraw.close(&mut tx, &missed).await?, None);
    tx.commit().await?;
    assert_eq!(tickets(&pool).await?, before);
    assert_eq!(coins(&pool, 1).await?, 0);

    let results = draw(&pool).await?.ok_or("no results")?;
    check_paid(&pool, &results, [750_000, 450_000, 300_000]).await?;
    assert_eq!(tickets(&pool).await?, []);
    Ok(())
}

/// A purchase takes the wallet first and the tickets second.
#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_draw_waits_for_a_purchase_and_counts_it(pool: PgPool) -> TestResult {
    for user in [1, 2, 3] {
        holder(&pool, Slot::Zayden, user, 100).await?;
    }
    let mut purchase = pool.begin().await?;
    sqlx::query!(
        "UPDATE gambling SET coins = 0 WHERE slot = 'zayden' AND user_id = 1"
    )
    .execute(&mut *purchase)
    .await?;

    let drawn = async { draw(&pool).await.map_err(|error| error.to_string()) };
    let (results, bought) = tokio::join!(drawn, async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        sqlx::query!(
            "UPDATE gambling_inventory SET quantity = quantity + 100
            WHERE slot = 'zayden' AND user_id = 1 AND item_id = $1",
            LOTTO_TICKET.id
        )
        .execute(&mut *purchase)
        .await?;
        purchase.commit().await
    });
    bought?;
    let results = results?.ok_or("no results")?;

    check_paid(&pool, &results, [1_000_000, 600_000, 400_000]).await?;
    assert_eq!(tickets(&pool).await?, []);
    Ok(())
}

#[test]
fn the_next_draw_is_the_coming_monday() {
    let seconds = |at: &str| at.parse::<Timestamp>().unwrap().as_second();
    for (now, draws) in [
        ("2026-03-02T00:00:00Z", "2026-03-09T00:00:00Z"),
        ("2026-03-04T12:00:00Z", "2026-03-09T00:00:00Z"),
        ("2026-03-08T23:59:59Z", "2026-03-09T00:00:00Z"),
    ] {
        let next = next_draw(now.parse().unwrap()).unwrap();
        assert_eq!(next, seconds(draws), "{now}");
    }
}
