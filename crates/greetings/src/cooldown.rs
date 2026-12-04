use std::sync::LazyLock;
use std::time::Duration;

use serenity::all::{GuildId, UserId};
use zayden_app::config::Cooldowns;
use zayden_core::cooldown::{Cooldowns as Limiter, whole_secs};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    UserWait(i64),
    GuildWait(i64),
}

fn period(secs: i32) -> Option<Duration> {
    u64::try_from(secs).ok().filter(|secs| *secs > 0).map(Duration::from_secs)
}

pub struct CooldownState {
    users: Limiter<(GuildId, UserId)>,
    guilds: Limiter<GuildId>,
}

impl CooldownState {
    #[must_use]
    pub fn new() -> Self {
        Self { users: Limiter::new(), guilds: Limiter::new() }
    }

    #[must_use]
    pub fn check_and_record(
        &self,
        guild_id: GuildId,
        user_id: UserId,
        limits: Cooldowns,
    ) -> Verdict {
        let user_key = (guild_id, user_id);
        let user_lease = match period(limits.user_secs) {
            Some(period) => match self.users.try_acquire(user_key, period) {
                Ok(lease) => Some(lease),
                Err(remaining) => {
                    return Verdict::UserWait(whole_secs(remaining));
                },
            },
            None => None,
        };

        if let Some(period) = period(limits.guild_secs)
            && let Err(remaining) = self.guilds.try_acquire(guild_id, period)
        {
            if let Some(lease) = user_lease {
                self.users.release(user_key, lease);
            }
            return Verdict::GuildWait(whole_secs(remaining));
        }

        Verdict::Allowed
    }
}

impl Default for CooldownState {
    fn default() -> Self {
        Self::new()
    }
}

pub static COOLDOWNS: LazyLock<CooldownState> = LazyLock::new(CooldownState::new);
