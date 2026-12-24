use sqlx::PgPool;

use crate::wallet::{USER, raw};

/// Gives `USER` a goal for today.
pub(crate) async fn goal(
    pool: &PgPool,
    id: &str,
    progress: i64,
    target: i64,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO gambling_goals (slot, user_id, goal_id, day, progress, target)
        VALUES ('zayden', $1, $2, (now() AT TIME ZONE 'UTC')::date, $3, $4)",
        raw(USER),
        id,
        progress,
        target
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// The stored `(goal, progress)` of `USER`, in the order they were added.
pub(crate) async fn stored(pool: &PgPool) -> sqlx::Result<Vec<(String, i64)>> {
    let rows = sqlx::query!(
        "SELECT goal_id, progress FROM gambling_goals
        WHERE slot = 'zayden' AND user_id = $1 ORDER BY id",
        raw(USER)
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.goal_id, row.progress)).collect())
}

/// Coins and gems of `USER`.
pub(crate) async fn balance(pool: &PgPool) -> sqlx::Result<(i64, i64)> {
    let row = sqlx::query!(
        "SELECT coins, gems FROM gambling WHERE slot = 'zayden' AND user_id = $1",
        raw(USER)
    )
    .fetch_one(pool)
    .await?;
    Ok((row.coins, row.gems))
}
