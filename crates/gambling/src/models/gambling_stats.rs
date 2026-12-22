use serenity::all::UserId;
use sqlx::PgConnection;
use sqlx::postgres::PgQueryResult;
use zayden_app::applications::Slot;
use zayden_app::stats::{self, Bump};
use zayden_core::as_i64;

use crate::HIGHERLOWER;

pub struct StatsManager;

impl StatsManager {
    pub async fn higherlower(
        conn: &mut PgConnection,
        slot: Slot,
        user_id: UserId,
        score: i32,
    ) -> sqlx::Result<PgQueryResult> {
        let user = as_i64(user_id.get());
        let result = sqlx::query_file!(
            "sql/StatsManager/higherlower.sql",
            slot.as_str(),
            user,
            score
        )
        .execute(&mut *conn)
        .await?;
        let amount = i64::from(score);
        stats::bump(conn, slot, None, &[Bump { user, stat: HIGHERLOWER, amount }])
            .await?;
        Ok(result)
    }
}
