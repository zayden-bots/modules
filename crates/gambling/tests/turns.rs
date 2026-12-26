#[path = "common/wallet.rs"]
mod wallet;

use std::time::Duration;

use gambling::games::blackjack::GameDetails;
use gambling::{EffectsManager, GameDelta, GameRow, Turn};
use serenity::all::{EmojiId, MessageId};
use sqlx::PgPool;
use tokio::time::sleep;
use wallet::{USER, raw, wallet};
use zayden_app::applications::Slot;

const BET: i64 = 100;
/// Long enough for a query that isn't blocked to finish.
const WAIT: Duration = Duration::from_millis(300);

const fn turn(number: usize) -> Turn {
    Turn { owner: USER, message: MessageId::new(9_001), number }
}

async fn coins(pool: &PgPool) -> sqlx::Result<Option<i64>> {
    Ok(GameRow::get(pool, Slot::Zayden, USER).await?.map(|row| row.coins))
}

/// Plays a turn that pays the bet back twice; `false` when it was already played.
async fn win(pool: &PgPool, turn: Turn) -> sqlx::Result<bool> {
    let Some(mut tx) = turn.play(pool, Slot::Zayden).await? else {
        return Ok(false);
    };
    let payout = GameDelta::coins(2 * BET);
    GameRow::commit_tx(&mut tx, Slot::Zayden, USER, &payout).await?;
    tx.commit().await?;
    Ok(true)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_turn_pays_once(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();

    assert!(win(&pool, turn(4)).await.unwrap());
    assert!(!win(&pool, turn(4)).await.unwrap());
    assert_eq!(coins(&pool).await.unwrap(), Some(1_200));

    assert!(win(&pool, turn(5)).await.unwrap(), "the next move is another turn");
    let other = Turn { message: MessageId::new(9_002), ..turn(4) };
    assert!(win(&pool, other).await.unwrap(), "so is a move in another game");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn two_presses_at_once_pay_once(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    let first = turn(4).play(&pool, Slot::Zayden).await.unwrap().unwrap();

    let late = tokio::spawn({
        let pool = pool.clone();
        async move { win(&pool, turn(4)).await }
    });
    sleep(WAIT).await;
    assert!(!late.is_finished(), "the second press waits for the first");

    first.commit().await.unwrap();
    assert!(!late.await.unwrap().unwrap());
    assert_eq!(coins(&pool).await.unwrap(), Some(1_000));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_move_that_failed_can_be_made_again(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();

    let failed = turn(4).play(&pool, Slot::Zayden).await.unwrap().unwrap();
    failed.rollback().await.unwrap();

    assert!(win(&pool, turn(4)).await.unwrap());
}

#[test]
fn every_blackjack_move_is_a_later_turn() {
    let card = EmojiId::new(7);
    let hand = |cards: usize| GameDetails::new(BET, vec![card; cards], card);

    assert_eq!(hand(2).turn(), 2);
    assert!(hand(3).turn() > hand(2).turn());
}

async fn add_effect(
    pool: &PgPool,
    item: &str,
    expiry: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO gambling_effects (slot, user_id, item_id, expiry)
        VALUES ('zayden', $1, $2, now() + $3::text::interval)",
        raw(USER),
        item,
        expiry
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn effects_left(pool: &PgPool) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar!("SELECT item_id FROM gambling_effects ORDER BY item_id")
        .fetch_all(pool)
        .await
}

/// The payout of a game with this bet, stored only when `commit` is set.
async fn payout(pool: &PgPool, win: bool, commit: bool) -> sqlx::Result<i64> {
    let mut tx = pool.begin().await?;
    let base = if win { 2 * BET } else { 0 };
    let result = EffectsManager::payout(
        &mut tx,
        Slot::Zayden,
        USER,
        "roll",
        BET,
        base,
        Some(win),
    )
    .await;
    if commit {
        tx.commit().await?;
    }
    Ok(result.payout)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_one_time_effect_is_kept_when_the_payout_fails(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    add_effect(&pool, "luckychip", None).await.unwrap();

    assert_eq!(payout(&pool, false, false).await.unwrap(), BET);
    assert_eq!(effects_left(&pool).await.unwrap(), ["luckychip"]);

    assert_eq!(payout(&pool, false, true).await.unwrap(), BET);
    assert_eq!(payout(&pool, false, true).await.unwrap(), 0, "it is used up");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn two_games_at_once_share_no_one_time_effect(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    add_effect(&pool, "luckychip", None).await.unwrap();

    let (one, two) =
        tokio::join!(payout(&pool, false, true), payout(&pool, false, true));

    assert_eq!(one.unwrap() + two.unwrap(), BET);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_expired_boost_no_longer_pays(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    add_effect(&pool, "payout5x", Some("10 minutes")).await.unwrap();
    add_effect(&pool, "payout10x", Some("-1 second")).await.unwrap();

    assert_eq!(payout(&pool, true, true).await.unwrap(), BET + 5 * BET);
    assert_eq!(effects_left(&pool).await.unwrap(), ["payout5x"]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn broken_effects_still_leave_the_base_payout(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    sqlx::query!("ALTER TABLE gambling_effects RENAME TO gone")
        .execute(&pool)
        .await
        .unwrap();

    let mut tx = pool.begin().await.unwrap();
    let result = EffectsManager::payout(
        &mut tx,
        Slot::Zayden,
        USER,
        "roll",
        BET,
        2 * BET,
        Some(true),
    )
    .await;
    let delta = GameDelta::coins(result.payout);
    GameRow::commit_tx(&mut tx, Slot::Zayden, USER, &delta).await.unwrap().unwrap();
    tx.commit().await.unwrap();

    assert_eq!(coins(&pool).await.unwrap(), Some(1_200));
}
