use sqlx::PgPool;

use crate::error::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UserSummary {
    pub correct: i64,
    pub wrong: i64,
    pub saves_used: i64,
    pub best_streak: i64,
    pub channels: i64,
    pub last_count_secs: Option<i64>,
}

pub async fn user_summary(
    pool: &PgPool,
    guild_id: i64,
    user_id: i64,
) -> Result<UserSummary> {
    let row = sqlx::query!(
        r#"SELECT
            COALESCE(SUM(correct), 0)::bigint AS "correct!",
            COALESCE(SUM(wrong), 0)::bigint AS "wrong!",
            COALESCE(SUM(saves_used), 0)::bigint AS "saves_used!",
            COALESCE(MAX(best_streak), 0)::bigint AS "best_streak!",
            COUNT(*) AS "channels!",
            EXTRACT(EPOCH FROM MAX(last_count_at))::bigint AS "last_count_secs?"
        FROM counting_user_stats WHERE guild_id = $1 AND user_id = $2"#,
        guild_id,
        user_id
    )
    .fetch_one(pool)
    .await?;
    Ok(UserSummary {
        correct: row.correct,
        wrong: row.wrong,
        saves_used: row.saves_used,
        best_streak: row.best_streak,
        channels: row.channels,
        last_count_secs: row.last_count_secs,
    })
}
