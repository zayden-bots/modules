use jiff::{SignedDuration, Timestamp};
use serenity::all::UserId;
use zayden_core::as_i64;

/// Accounts younger than this win nothing, so throwaway accounts can't farm rewards.
pub const MIN_ACCOUNT_AGE: SignedDuration = SignedDuration::from_hours(7 * 24);

const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;

/// The highest user id old enough for rewards: ids hold their creation time.
#[must_use]
pub fn newest_eligible(now: Timestamp) -> i64 {
    let oldest = now.checked_sub(MIN_ACCOUNT_AGE).unwrap_or(Timestamp::MIN);
    (oldest.as_millisecond() - DISCORD_EPOCH_MS).max(0) << 22
}

#[must_use]
pub fn is_eligible(user: UserId, now: Timestamp) -> bool {
    as_i64(user.get()) <= newest_eligible(now)
}

/// When the account becomes old enough.
#[must_use]
pub fn eligible_at(user: UserId) -> Timestamp {
    Timestamp::from_millisecond((as_i64(user.get()) >> 22) + DISCORD_EPOCH_MS)
        .and_then(|created| created.checked_add(MIN_ACCOUNT_AGE))
        .unwrap_or(Timestamp::MIN)
}
