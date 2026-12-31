use serenity::all::{GuildId, RoleId};
use sqlx::{PgExecutor, PgPool};
use zayden_app::applications::Slot;
use zayden_app::config::{Area, Field, Shown, changes};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;
use zayden_core::as_u64;

use crate::error::Result;

const fn area(slot: Slot) -> Area {
    Area::new("Punishments").slot(slot)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PunishmentSettings {
    pub channel_id: Option<i64>,
    pub role_id: Option<i64>,
}

impl PunishmentSettings {
    /// Nobody can punish until a role is set; @everyone's id is the guild's.
    #[must_use]
    pub fn can_punish(&self, guild_id: GuildId, roles: &[RoleId]) -> bool {
        self.role_id.map(as_u64).is_some_and(|role| {
            role == guild_id.get() || roles.iter().any(|held| held.get() == role)
        })
    }

    fn shown(&self) -> Vec<Field> {
        vec![
            ("Channel", Shown::channel(self.channel_id)),
            ("Who can punish", Shown::role(self.role_id)),
        ]
    }
}

pub async fn get(
    executor: impl PgExecutor<'_>,
    guild_id: i64,
    slot: Slot,
) -> Result<PunishmentSettings> {
    let settings = sqlx::query_as!(
        PunishmentSettings,
        "SELECT channel_id, role_id FROM punishment_settings
        WHERE guild_id = $1 AND slot = $2",
        guild_id,
        slot.as_str()
    )
    .fetch_optional(executor)
    .await?;
    Ok(settings.unwrap_or_default())
}

/// `None` keeps the stored value.
pub async fn set(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    channel_id: Option<i64>,
    role_id: Option<i64>,
    by: Editor,
) -> Result<PunishmentSettings> {
    let area = area(slot);
    let mut tx = pool.begin().await?;
    area.lock(&mut tx, guild_id).await?;
    let old = get(&mut *tx, guild_id, slot).await?;
    ensure_guild(&mut *tx, guild_id).await?;
    let settings = sqlx::query_as!(
        PunishmentSettings,
        "INSERT INTO punishment_settings AS s (guild_id, slot, channel_id, role_id)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (guild_id, slot) DO UPDATE SET
            channel_id = COALESCE(EXCLUDED.channel_id, s.channel_id),
            role_id = COALESCE(EXCLUDED.role_id, s.role_id)
        RETURNING channel_id, role_id",
        guild_id,
        slot.as_str(),
        channel_id,
        role_id
    )
    .fetch_one(&mut *tx)
    .await?;
    area.log(&mut tx, guild_id, by, &changes(&old.shown(), &settings.shown()))
        .await?;
    tx.commit().await?;
    Ok(settings)
}
