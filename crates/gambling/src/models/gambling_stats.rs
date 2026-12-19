use serenity::all::UserId;
use sqlx::PgConnection;
use sqlx::postgres::PgQueryResult;
use zayden_app::applications::Slot;
use zayden_core::as_i64;

pub struct StatsManager;

impl StatsManager {
    pub async fn higherlower(
        conn: &mut PgConnection,
        slot: Slot,
        user_id: UserId,
        score: i32,
    ) -> sqlx::Result<PgQueryResult> {
        sqlx::query_file!(
            "sql/StatsManager/higherlower.sql",
            slot.as_str(),
            as_i64(user_id.get()),
            score
        )
        .execute(conn)
        .await
    }
}
