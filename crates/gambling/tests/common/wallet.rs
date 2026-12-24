use serenity::all::UserId;
use sqlx::PgPool;

/// Created in 2016, so old enough to earn rewards.
pub(crate) const USER: UserId = UserId::new(211_486_447_369_322_506);

pub(crate) const fn raw(user: UserId) -> i64 {
    user.get().cast_signed()
}

pub(crate) async fn wallet(
    pool: &PgPool,
    user: UserId,
    coins: i64,
) -> sqlx::Result<()> {
    zayden_app::parents::ensure_user(pool, raw(user), "tester").await?;
    sqlx::query!(
        "INSERT INTO gambling (slot, user_id, coins, gems) VALUES ('zayden', $1, $2, 0)",
        raw(user),
        coins
    )
    .execute(pool)
    .await?;
    Ok(())
}
