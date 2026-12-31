use jiff::{SignedDuration, Timestamp};
use serenity::all::UserId;
use sqlx::{PgConnection, PgExecutor};
use zayden_app::config::{Area, Field, Shown, changes};
use zayden_app::mod_log::Editor;
use zayden_core::as_i64;

const MIN_ACCOUNT_DAYS: i16 = 7;

/// Accounts younger than this win nothing, so throwaway accounts can't farm rewards.
pub const MIN_ACCOUNT_AGE: SignedDuration = days(MIN_ACCOUNT_DAYS);

const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;

const AREA: Area = Area::new("Rewards");

const fn days(days: i16) -> SignedDuration {
    SignedDuration::from_hours(days as i64 * 24)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RewardRules {
    pub min_account_days: i16,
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
        conn: &mut PgConnection,
        guild: i64,
        by: Editor,
    ) -> sqlx::Result<()> {
        AREA.lock(conn, guild).await?;
        let old = Self::load(&mut *conn, guild).await?;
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
        .execute(&mut *conn)
        .await?;
        AREA.log(conn, guild, by, &changes(&old.shown(), &self.shown())).await
    }

    fn shown(self) -> [Field; 2] {
        let days = |days: i16| {
            let unit = if days == 1 { "day" } else { "days" };
            Shown::plain(format_args!("{days} {unit}"))
        };
        [
            ("Minimum account age", days(self.min_account_days)),
            ("Minimum time in this server", days(self.min_member_days)),
        ]
    }

    #[must_use]
    pub fn newest_eligible(self, now: Timestamp) -> i64 {
        newest_after(now, days(self.min_account_days))
    }

    #[must_use]
    pub fn accepts_account(self, user: UserId, now: Timestamp) -> bool {
        as_i64(user.get()) <= self.newest_eligible(now)
    }

    #[must_use]
    pub fn eligible_at(self, user: UserId) -> Timestamp {
        old_enough_at(user, days(self.min_account_days))
    }

    #[must_use]
    pub fn accepts_member(self, joined_at: Timestamp, now: Timestamp) -> bool {
        now.duration_since(joined_at) >= days(self.min_member_days)
    }
}

fn newest_after(now: Timestamp, age: SignedDuration) -> i64 {
    let oldest = now.checked_sub(age).unwrap_or(Timestamp::MIN);
    (oldest.as_millisecond() - DISCORD_EPOCH_MS).max(0) << 22
}

fn old_enough_at(user: UserId, age: SignedDuration) -> Timestamp {
    Timestamp::from_millisecond((as_i64(user.get()) >> 22) + DISCORD_EPOCH_MS)
        .and_then(|created| created.checked_add(age))
        .unwrap_or(Timestamp::MIN)
}

#[must_use]
pub fn newest_eligible(now: Timestamp) -> i64 {
    newest_after(now, MIN_ACCOUNT_AGE)
}

#[must_use]
pub fn is_eligible(user: UserId, now: Timestamp) -> bool {
    as_i64(user.get()) <= newest_eligible(now)
}

#[must_use]
pub fn eligible_at(user: UserId) -> Timestamp {
    old_enough_at(user, MIN_ACCOUNT_AGE)
}
