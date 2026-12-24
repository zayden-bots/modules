use counting::automation::{NOTIFY_FANOUT, Notification, NotifyMode};
use counting::tasks::queue_notifications;
use sqlx::PgPool;
use zayden_core::DM_TASK;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn due(users: impl IntoIterator<Item = i64>) -> Vec<Notification> {
    users
        .into_iter()
        .map(|user_id| Notification {
            id: user_id,
            user_id,
            mode: NotifyMode::Each,
            n: 10,
        })
        .collect()
}

async fn opt_out(pool: &PgPool, user: i64) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    zayden_app::privacy::set(&mut conn, user, &[("direct_messages", false)]).await
}

async fn queue(pool: &PgPool, due: &[Notification]) -> counting::Result<()> {
    let message = serde_json::json!({ "content": "reached" });
    queue_notifications(pool, 1, due, 10, &message).await
}

async fn recipients(pool: &PgPool) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar!(
        r#"SELECT (payload->>'user_id')::bigint AS "user!"
        FROM scheduled_tasks WHERE application_id = 1 AND kind = $1
        ORDER BY 1"#,
        DM_TASK
    )
    .fetch_all(pool)
    .await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn people_who_opted_out_get_no_direct_message(pool: PgPool) -> TestResult {
    opt_out(&pool, 2).await?;

    queue(&pool, &due([1, 2, 3])).await?;

    assert_eq!(recipients(&pool).await?, [1, 3]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn nothing_is_queued_when_everyone_opted_out(pool: PgPool) -> TestResult {
    opt_out(&pool, 2).await?;

    queue(&pool, &due([2])).await?;

    assert_eq!(recipients(&pool).await?, [0_i64; 0]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn opting_out_takes_no_place_in_the_fan_out(pool: PgPool) -> TestResult {
    let users = i64::try_from(NOTIFY_FANOUT)? + 1;
    opt_out(&pool, 1).await?;

    queue(&pool, &due(1..=users)).await?;

    assert_eq!(recipients(&pool).await?, (2..=users).collect::<Vec<_>>());
    Ok(())
}
