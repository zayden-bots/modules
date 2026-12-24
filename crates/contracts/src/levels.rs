use async_trait::async_trait;
use serenity::all::{GuildId, UserId};
use sqlx::PgConnection;
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, Scope};

use crate::ContractError;

/// A member's level in one server, as milestone rules name it.
pub const LEVEL_STAT: &str = "levels.level";

/// XP needed to go from `level` to `level + 1`.
#[must_use]
pub const fn level_up_xp(level: i32) -> i32 {
    (3 * level * level) + (50 * level) + 100
}

/// Level reached with `total` lifetime XP, and the XP already earned into it.
/// Matches the SQL `xp_level` function and the incremental level-up rule.
#[must_use]
pub fn level_for_total(total: i64) -> (i32, i64) {
    let mut level: i32 = 0;
    let mut remaining = total.max(0);
    loop {
        let l = i64::from(level);
        let need = 3 * l * l + 50 * l + 100;
        if remaining < need {
            return (level, remaining);
        }
        remaining -= need;
        level += 1;
    }
}

/// `guild: None` is a global (per-slot) level-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelUp {
    pub slot: Slot,
    pub guild: Option<GuildId>,
    pub user: UserId,
    pub level: i32,
}

#[async_trait]
pub trait LevelUpListener: Send + Sync {
    async fn on_level_up(
        &self,
        conn: &mut PgConnection,
        ev: &LevelUp,
    ) -> Result<(), ContractError>;
}

#[async_trait]
pub trait LevelReader: Send + Sync {
    async fn global_level(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
    ) -> Result<i32, ContractError>;

    async fn guild_level(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        guild: GuildId,
        user: UserId,
    ) -> Result<i32, ContractError>;
}

/// The level over all servers, whether or not this one has levels on. 0 in a bot
/// without levels.
pub async fn global_level(
    conn: &mut PgConnection,
    caps: &Capabilities,
    slot: Slot,
    user: UserId,
) -> Result<i32, ContractError> {
    match caps.get::<dyn LevelReader>(Scope::new(None, slot)).await {
        Some(levels) => levels.global_level(conn, slot, user).await,
        None => Ok(0),
    }
}
