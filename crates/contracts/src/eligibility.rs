use jiff::{SignedDuration, Timestamp};
use serenity::all::UserId;
use sqlx::PgExecutor;
use zayden_core::as_i64;

const MIN_ACCOUNT_DAYS: i16 = 7;

/// Accounts younger than this win nothing, so throwaway accounts can't farm rewards.
pub const MIN_ACCOUNT_AGE: SignedDuration = days(MIN_ACCOUNT_DAYS);

const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;

const fn days(days: i16) -> SignedDuration {
    SignedDuration::from_hours(days as i64 * 24)
}

/// Who can earn a server's own rewards. Coins and prizes that count in every server
/// always use `MIN_ACCOUNT_AGE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RewardRules {
    pub min_account_days: i16,
    /// Checked for activity XP only, because it needs a member lookup.
    pub min_member_days: i16,
}

impl Default for RewardRules {
    fn default() -> Self {
        Self { min_account_days: MIN_ACCOUNT_DAYS, min_member_days: 0 }
    }
}

impl RewardRules {
    pub async fn load(
        executor: impl PgExecutor<'_>,
        guild: i64,
    ) -> sqlx::Result<Self> {
        let rules = sqlx::query_as!(
            Self,
            "SELECT min_account_days, min_member_days FROM guild_reward_rules
             WHERE guild_id = $1",
            guild
        )
        .fetch_optional(executor)
        .await?;
        Ok(rules.unwrap_or_default())
    }

    pub async fn save(
        self,
        executor: impl PgExecutor<'_>,
        guild: i64,
    ) -> sqlx::Result<()> {
        sqlx::query!(
            "INSERT INTO guild_reward_rules (guild_id, min_account_days, min_member_days)
             VALUES ($1, $2, $3)
             ON CONFLICT (guild_id) DO UPDATE
             SET min_account_days = EXCLUDED.min_account_days,
                 min_member_days = EXCLUDED.min_member_days",
            guild,
            self.min_account_days,
            self.min_member_days
        )
        .execute(executor)
        .await?;
        Ok(())
    }

    /// The highest user id old enough for this server's rewards.
    #[must_use]
    pub fn newest_eligible(self, now: Timestamp) -> i64 {
        newest_after(now, days(self.min_account_days))
    }

    #[must_use]
    pub fn accepts_account(self, user: UserId, now: Timestamp) -> bool {
        as_i64(user.get()) <= self.newest_eligible(now)
    }

    /// When the account becomes old enough.
    #[must_use]
    pub fn eligible_at(self, user: UserId) -> Timestamp {
        old_enough_at(user, days(self.min_account_days))
    }

    #[must_use]
    pub fn accepts_member(self, joined_at: Timestamp, now: Timestamp) -> bool {
        now.duration_since(joined_at) >= days(self.min_member_days)
    }
}

/// Ids hold their creation time, so an age is a highest id.
fn newest_after(now: Timestamp, age: SignedDuration) -> i64 {
    let oldest = now.checked_sub(age).unwrap_or(Timestamp::MIN);
    (oldest.as_millisecond() - DISCORD_EPOCH_MS).max(0) << 22
}

fn old_enough_at(user: UserId, age: SignedDuration) -> Timestamp {
    Timestamp::from_millisecond((as_i64(user.get()) >> 22) + DISCORD_EPOCH_MS)
        .and_then(|created| created.checked_add(age))
        .unwrap_or(Timestamp::MIN)
}

/// The highest user id old enough for rewards.
#[must_use]
pub fn newest_eligible(now: Timestamp) -> i64 {
    newest_after(now, MIN_ACCOUNT_AGE)
}

#[must_use]
pub fn is_eligible(user: UserId, now: Timestamp) -> bool {
    as_i64(user.get()) <= newest_eligible(now)
}

/// When the account becomes old enough.
#[must_use]
pub fn eligible_at(user: UserId) -> Timestamp {
    old_enough_at(user, MIN_ACCOUNT_AGE)
}
