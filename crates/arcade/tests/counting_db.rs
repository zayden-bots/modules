use arcade::counting::{self, CountState, CountingRow, ResetReason, Verdict};
use sqlx::PgPool;

const GUILD: i64 = 1;
const CHANNEL: i64 = 100;

async fn setup(pool: &PgPool) {
    let channel_set = counting::set_channel(pool, GUILD, CHANNEL).await;
    assert!(channel_set.is_ok());
}

async fn count(pool: &PgPool, user: i64, n: i64) -> Option<Verdict> {
    counting::apply(pool, GUILD, CHANNEL, user, n).await.ok().flatten()
}

async fn state(pool: &PgPool) -> CountState {
    let row = counting::get(pool, GUILD).await.ok().flatten();
    row.map_or_default(|row| row.state)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn no_row_is_ignored(pool: PgPool) {
    assert_eq!(counting::apply(&pool, GUILD, CHANNEL, 5, 1).await.unwrap(), None);
    assert_eq!(counting::get(&pool, GUILD).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn counts_in_sequence_and_ignores_other_channels(pool: PgPool) {
    setup(&pool).await;
    assert!(matches!(count(&pool, 1, 1).await, Some(Verdict::Counted { .. })));
    assert!(matches!(count(&pool, 2, 2).await, Some(Verdict::Counted { .. })));
    assert!(matches!(count(&pool, 1, 3).await, Some(Verdict::Counted { .. })));
    assert_eq!(state(&pool).await, CountState {
        current: 3,
        best: 3,
        last_user_id: Some(1),
        fails: 0
    });

    let other = counting::apply(&pool, GUILD, CHANNEL + 1, 2, 4).await.unwrap();
    assert_eq!(other, None);
    assert_eq!(state(&pool).await.current, 3);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn double_count_resets(pool: PgPool) {
    setup(&pool).await;
    count(&pool, 1, 1).await;
    count(&pool, 2, 2).await;
    count(&pool, 1, 3).await;
    let verdict = count(&pool, 1, 4).await;
    assert!(matches!(
        verdict,
        Some(Verdict::Reset { reached: 3, reason: ResetReason::DoubleCount, .. })
    ));
    assert_eq!(state(&pool).await, CountState {
        current: 0,
        best: 3,
        last_user_id: None,
        fails: 1
    });
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn wrong_number_resets(pool: PgPool) {
    setup(&pool).await;
    count(&pool, 1, 1).await;
    let verdict = count(&pool, 2, 5).await;
    assert!(matches!(
        verdict,
        Some(Verdict::Reset {
            reached: 1,
            reason: ResetReason::WrongNumber { expected: 2 },
            ..
        })
    ));
    assert_eq!(state(&pool).await.fails, 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn wrong_start_writes_nothing(pool: PgPool) {
    setup(&pool).await;
    let before = state(&pool).await;
    assert_eq!(count(&pool, 1, 7).await, Some(Verdict::WrongStart));
    assert_eq!(state(&pool).await, before);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_channel_resets_only_when_it_moves(pool: PgPool) {
    setup(&pool).await;
    count(&pool, 1, 1).await;
    count(&pool, 2, 2).await;
    count(&pool, 2, 3).await;
    count(&pool, 1, 9).await;
    let before = state(&pool).await;
    assert_eq!((before.best, before.fails), (2, 1));

    count(&pool, 1, 1).await;
    counting::set_channel(&pool, GUILD, CHANNEL).await.unwrap();
    assert_eq!(state(&pool).await.current, 1);

    counting::set_channel(&pool, GUILD, CHANNEL + 1).await.unwrap();
    assert_eq!(state(&pool).await, CountState {
        current: 0,
        best: 2,
        last_user_id: None,
        fails: 1
    });
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn disable_clears_channel_and_keeps_stats(pool: PgPool) {
    setup(&pool).await;
    count(&pool, 1, 1).await;
    count(&pool, 2, 2).await;
    counting::disable(&pool, GUILD).await.unwrap();

    let row = counting::get(&pool, GUILD).await.unwrap().unwrap();
    assert_eq!(row, CountingRow {
        channel_id: None,
        state: CountState { current: 0, best: 2, last_user_id: None, fails: 0 },
    });
    assert_eq!(count(&pool, 1, 1).await, None);
}
