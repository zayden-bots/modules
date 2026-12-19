use arcade::Game;
use arcade::scores::{self, ScoreRow, page_of_rank};
use sqlx::PgPool;
use zayden_app::applications::Slot;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn award_sums_score_and_keeps_best(pool: PgPool) {
    scores::award(&pool, Slot::Zayden, 1, 10, Game::Hangman, 3).await.unwrap();
    scores::award(&pool, Slot::Zayden, 1, 10, Game::Hangman, 2).await.unwrap();
    scores::award(&pool, Slot::Zayden, 1, 10, Game::Hangman, 0).await.unwrap();

    let page =
        scores::page(&pool, Slot::Zayden, Game::Hangman, Some(1), 1).await.unwrap();
    assert_eq!(page.rows, [ScoreRow { user_id: 10, score: 6, best: 3 }]);
    assert!(!page.has_next);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pagination(pool: PgPool) {
    for user in 1..=25 {
        scores::award(&pool, Slot::Zayden, 1, user, Game::Pie, 1).await.unwrap();
    }
    let first =
        scores::page(&pool, Slot::Zayden, Game::Pie, Some(1), 1).await.unwrap();
    assert_eq!(first.rows.len(), 10);
    assert!(first.has_next);
    let last =
        scores::page(&pool, Slot::Zayden, Game::Pie, Some(1), 3).await.unwrap();
    assert_eq!(last.rows.len(), 5);
    assert!(!last.has_next);
    let beyond =
        scores::page(&pool, Slot::Zayden, Game::Pie, Some(1), 4).await.unwrap();
    assert_eq!(beyond.rows, []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn ordering_is_score_then_best_then_user(pool: PgPool) {
    scores::award(&pool, Slot::Zayden, 1, 5, Game::Pie, 2).await.unwrap();
    scores::award(&pool, Slot::Zayden, 1, 4, Game::Pie, 1).await.unwrap();
    scores::award(&pool, Slot::Zayden, 1, 4, Game::Pie, 1).await.unwrap();
    scores::award(&pool, Slot::Zayden, 1, 3, Game::Pie, 2).await.unwrap();
    scores::award(&pool, Slot::Zayden, 1, 9, Game::Pie, 5).await.unwrap();

    let page =
        scores::page(&pool, Slot::Zayden, Game::Pie, Some(1), 1).await.unwrap();
    let users: Vec<i64> = page.rows.iter().map(|row| row.user_id).collect();
    assert_eq!(users, [9, 3, 5, 4]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn global_sums_across_guilds(pool: PgPool) {
    scores::award(&pool, Slot::Zayden, 1, 10, Game::Scramble, 2).await.unwrap();
    scores::award(&pool, Slot::Zayden, 2, 10, Game::Scramble, 3).await.unwrap();
    scores::award(&pool, Slot::Zayden, 2, 11, Game::Scramble, 1).await.unwrap();
    scores::award(&pool, Slot::Zayden, 2, 10, Game::Pie, 9).await.unwrap();

    let global =
        scores::page(&pool, Slot::Zayden, Game::Scramble, None, 1).await.unwrap();
    assert_eq!(global.rows, [
        ScoreRow { user_id: 10, score: 5, best: 3 },
        ScoreRow { user_id: 11, score: 1, best: 1 },
    ]);
    let local =
        scores::page(&pool, Slot::Zayden, Game::Scramble, Some(1), 1).await.unwrap();
    assert_eq!(local.rows, [ScoreRow { user_id: 10, score: 2, best: 2 }]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn rank_and_unranked(pool: PgPool) {
    for user in 1..=12 {
        scores::award(
            &pool,
            Slot::Zayden,
            1,
            user,
            Game::Hangman,
            20 - i32::try_from(user).unwrap(),
        )
        .await
        .unwrap();
    }
    assert_eq!(
        scores::rank(&pool, Slot::Zayden, Game::Hangman, Some(1), 1).await.unwrap(),
        Some(1)
    );
    assert_eq!(
        scores::rank(&pool, Slot::Zayden, Game::Hangman, Some(1), 12).await.unwrap(),
        Some(12)
    );
    assert_eq!(
        scores::rank(&pool, Slot::Zayden, Game::Hangman, None, 11).await.unwrap(),
        Some(11)
    );
    assert_eq!(
        scores::rank(&pool, Slot::Zayden, Game::Hangman, Some(1), 99).await.unwrap(),
        None
    );
    assert_eq!(
        scores::rank(&pool, Slot::Zayden, Game::Pie, Some(1), 1).await.unwrap(),
        None
    );
}

#[test]
fn page_of_rank_clamps() {
    assert_eq!(page_of_rank(-5), 1);
    assert_eq!(page_of_rank(1), 1);
    assert_eq!(page_of_rank(10), 1);
    assert_eq!(page_of_rank(11), 2);
    assert_eq!(page_of_rank(25), 3);
    assert_eq!(page_of_rank(i64::MAX), 10_000);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn scores_are_isolated_by_slot(pool: PgPool) {
    scores::award(&pool, Slot::Zayden, 1, 10, Game::Pie, 3).await.unwrap();
    scores::award(&pool, Slot::Maria, 1, 10, Game::Pie, 2).await.unwrap();

    let zayden =
        scores::page(&pool, Slot::Zayden, Game::Pie, Some(1), 1).await.unwrap();
    assert_eq!(zayden.rows, [ScoreRow { user_id: 10, score: 3, best: 3 }]);
    let maria = scores::page(&pool, Slot::Maria, Game::Pie, None, 1).await.unwrap();
    assert_eq!(maria.rows, [ScoreRow { user_id: 10, score: 2, best: 2 }]);
    assert_eq!(
        scores::rank(&pool, Slot::Maria, Game::Hangman, None, 10).await.unwrap(),
        None
    );
}
