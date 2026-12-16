use sqlx::{PgPool, Postgres, Transaction};

use crate::error::Result;

async fn lock(
    tx: &mut Transaction<'_, Postgres>,
    channel_id: i64,
    role_id: i64,
) -> Result<()> {
    sqlx::query_scalar!(
        r#"SELECT 1 AS "locked!" FROM pg_advisory_xact_lock(
            hashtextextended('counting_holder:' || $1::bigint::text || ':' || $2::bigint::text, 0))"#,
        channel_id,
        role_id
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn clear_in(
    tx: &mut Transaction<'_, Postgres>,
    channel_id: i64,
    role_id: i64,
) -> Result<()> {
    lock(tx, channel_id, role_id).await?;
    sqlx::query!(
        "DELETE FROM counting_role_holders WHERE channel_id = $1 AND role_id = $2",
        channel_id,
        role_id
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn release_if_unused(
    tx: &mut Transaction<'_, Postgres>,
    channel_id: i64,
    role_id: i64,
) -> Result<()> {
    let used = sqlx::query_scalar!(
        r#"SELECT (
            EXISTS(SELECT 1 FROM counting_rules
                WHERE channel_id = $1 AND action_kind = 'unique_role' AND role_id = $2)
            OR EXISTS(SELECT 1 FROM counting_channels
                WHERE channel_id = $1 AND (last_counter_role_id = $2 OR ruiner_role_id = $2))
            OR EXISTS(SELECT 1 FROM counting_position_roles
                WHERE channel_id = $1 AND role_id = $2)
        ) AS "used!""#,
        channel_id,
        role_id
    )
    .fetch_one(&mut **tx)
    .await?;
    if !used {
        clear_in(tx, channel_id, role_id).await?;
    }
    Ok(())
}

pub async fn swap_unique(
    pool: &PgPool,
    channel_id: i64,
    role_id: i64,
    user_id: i64,
) -> Result<Vec<i64>> {
    let mut tx = pool.begin().await?;
    lock(&mut tx, channel_id, role_id).await?;
    let previous = sqlx::query_scalar!(
        "DELETE FROM counting_role_holders
        WHERE channel_id = $1 AND role_id = $2 AND user_id <> $3
        RETURNING user_id",
        channel_id,
        role_id,
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO counting_role_holders (channel_id, role_id, user_id)
        VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        channel_id,
        role_id,
        user_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(previous)
}

pub async fn is_holder(
    pool: &PgPool,
    channel_id: i64,
    role_id: i64,
    user_id: i64,
) -> Result<bool> {
    let held = sqlx::query_scalar!(
        r#"SELECT EXISTS(
            SELECT 1 FROM counting_role_holders WHERE channel_id = $1 AND role_id = $2 AND user_id = $3
        ) AS "held!""#,
        channel_id,
        role_id,
        user_id
    )
    .fetch_one(pool)
    .await?;
    Ok(held)
}

pub async fn holders(
    pool: &PgPool,
    channel_id: i64,
    role_id: i64,
) -> Result<Vec<i64>> {
    let users = sqlx::query_scalar!(
        "SELECT user_id FROM counting_role_holders WHERE channel_id = $1 AND role_id = $2
        ORDER BY user_id",
        channel_id,
        role_id
    )
    .fetch_all(pool)
    .await?;
    Ok(users)
}

pub async fn replace_holders(
    pool: &PgPool,
    channel_id: i64,
    role_id: i64,
    users: &[i64],
) -> Result<()> {
    let mut tx = pool.begin().await?;
    lock(&mut tx, channel_id, role_id).await?;
    sqlx::query!(
        "DELETE FROM counting_role_holders
        WHERE channel_id = $1 AND role_id = $2 AND NOT (user_id = ANY($3))",
        channel_id,
        role_id,
        users
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO counting_role_holders (channel_id, role_id, user_id)
        SELECT $1, $2, user_id FROM UNNEST($3::bigint[]) AS u(user_id)
        ON CONFLICT DO NOTHING",
        channel_id,
        role_id,
        users
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn remove_holder(
    pool: &PgPool,
    channel_id: i64,
    role_id: i64,
    user_id: i64,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    lock(&mut tx, channel_id, role_id).await?;
    sqlx::query!(
        "DELETE FROM counting_role_holders WHERE channel_id = $1 AND role_id = $2 AND user_id = $3",
        channel_id,
        role_id,
        user_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn restore_holder(
    pool: &PgPool,
    channel_id: i64,
    role_id: i64,
    user_id: i64,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    lock(&mut tx, channel_id, role_id).await?;
    sqlx::query!(
        "INSERT INTO counting_role_holders (channel_id, role_id, user_id)
        SELECT $1, $2, $3 WHERE EXISTS (SELECT 1 FROM counting_channels WHERE channel_id = $1)
        ON CONFLICT DO NOTHING",
        channel_id,
        role_id,
        user_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
