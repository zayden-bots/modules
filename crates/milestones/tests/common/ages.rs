use contracts::eligibility::RewardRules;
use jiff::{SignedDuration, Timestamp};
use sqlx::PgPool;
use zayden_app::parents::ensure_guild;

/// The id of an account made that long ago.
pub(crate) fn created_days_ago(days: i64) -> Option<i64> {
    let created =
        Timestamp::now().checked_sub(SignedDuration::from_hours(days * 24)).ok()?;
    Some((created.as_millisecond() - 1_420_070_400_000) << 22)
}

pub(crate) async fn set_account_age(
    pool: &PgPool,
    guild: i64,
    days: i16,
) -> sqlx::Result<()> {
    ensure_guild(pool, guild).await?;
    let rules = RewardRules { min_account_days: days, ..RewardRules::default() };
    rules.save(pool, guild).await
}
