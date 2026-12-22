use sqlx::PgPool;
use zayden_app::applications::Slot;

pub(crate) const ZAYDEN_APP: i64 = 1_001;
pub(crate) const MARIA_APP: i64 = 1_002;

/// Without a default application no task is queued.
pub(crate) async fn register_apps(pool: &PgPool) -> sqlx::Result<()> {
    for (slot, id) in [(Slot::Zayden, ZAYDEN_APP), (Slot::Maria, MARIA_APP)] {
        sqlx::query!(
            "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
             VALUES ($1, $2, 'default', $1, $2)",
            id,
            slot.as_str()
        )
        .execute(pool)
        .await?;
    }
    Ok(())
}
