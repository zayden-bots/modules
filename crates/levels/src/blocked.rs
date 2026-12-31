use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use serenity::all::{Channel, GenericChannelId, GuildId, Http};
use sqlx::PgPool;
use tracing::warn;
use zayden_app::config::{Area, GuildSettings, Shown, added, removed};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;
use zayden_core::{as_i64, as_u64};

use crate::LevelsError;

pub const MAX_BLOCKED_CHANNELS: i64 = 50;

const CACHE_CAPACITY: u64 = 10_000;
const PARENT_TTL: Duration = Duration::from_hours(1);
const AREA: Area = Area::new("Levels");

fn line(channel_id: i64) -> String {
    format!("channel without XP {}", Shown::channel(Some(channel_id)))
}

pub async fn list(pool: &PgPool, guild_id: i64) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar!(
        "SELECT channel_id FROM guild_xp_blocked_channels
        WHERE guild_id = $1
        ORDER BY channel_id",
        guild_id
    )
    .fetch_all(pool)
    .await
}

pub async fn add(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    by: Editor,
) -> Result<bool, LevelsError> {
    let mut tx = pool.begin().await?;

    AREA.lock(&mut tx, guild_id).await?;
    ensure_guild(&mut *tx, guild_id).await?;

    // Serialises concurrent adds for one guild so the cap cannot be overshot.
    sqlx::query_scalar!("SELECT id FROM guilds WHERE id = $1 FOR UPDATE", guild_id)
        .fetch_one(&mut *tx)
        .await?;

    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT 1 FROM guild_xp_blocked_channels
            WHERE guild_id = $1 AND channel_id = $2
        ) AS "exists!""#,
        guild_id,
        channel_id
    )
    .fetch_one(&mut *tx)
    .await?;

    if exists {
        return Ok(false);
    }

    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM guild_xp_blocked_channels
        WHERE guild_id = $1"#,
        guild_id
    )
    .fetch_one(&mut *tx)
    .await?;

    if count >= MAX_BLOCKED_CHANNELS {
        return Err(LevelsError::BlockedChannelsFull);
    }

    let inserted = sqlx::query!(
        "INSERT INTO guild_xp_blocked_channels (guild_id, channel_id)
        VALUES ($1, $2)
        ON CONFLICT DO NOTHING",
        guild_id,
        channel_id
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;

    if inserted {
        AREA.log(&mut tx, guild_id, by, &[added(line(channel_id))]).await?;
    }
    tx.commit().await?;

    Ok(inserted)
}

pub async fn remove(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    by: Editor,
) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild_id).await?;
    let deleted = sqlx::query!(
        "DELETE FROM guild_xp_blocked_channels
        WHERE guild_id = $1 AND channel_id = $2",
        guild_id,
        channel_id
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;

    if deleted {
        AREA.log(&mut tx, guild_id, by, &[removed(line(channel_id))]).await?;
    }
    tx.commit().await?;

    Ok(deleted)
}

pub(crate) struct BlockedChannels {
    blocked: GuildSettings<i64, Arc<HashSet<u64>>>,
    parents: Cache<GenericChannelId, Option<u64>>,
}

impl BlockedChannels {
    pub(crate) fn new() -> Self {
        Self {
            blocked: GuildSettings::new(CACHE_CAPACITY),
            parents: Cache::builder()
                .max_capacity(CACHE_CAPACITY)
                .time_to_live(PARENT_TTL)
                .build(),
        }
    }

    pub(crate) async fn covers(
        &self,
        pool: &PgPool,
        http: &Http,
        guild: GuildId,
        channel: GenericChannelId,
    ) -> bool {
        let Some(set) = self.of(pool, as_i64(guild.get())).await else {
            return false;
        };
        if set.is_empty() {
            return false;
        }
        if set.contains(&channel.get()) {
            return true;
        }

        self.parent_of(http, guild, channel)
            .await
            .is_none_or(|parent| parent.is_some_and(|parent| set.contains(&parent)))
    }

    async fn of(&self, pool: &PgPool, guild_id: i64) -> Option<Arc<HashSet<u64>>> {
        if let Some(set) = self.blocked.get(&guild_id).await {
            return Some(set);
        }

        match list(pool, guild_id).await {
            Ok(ids) => {
                let set: Arc<HashSet<u64>> =
                    Arc::new(ids.into_iter().map(as_u64).collect());
                self.blocked.insert(guild_id, Arc::clone(&set)).await;
                Some(set)
            },
            Err(e) => {
                warn!(guild_id, error = %e, "failed to load blocked XP channels; awarding XP");
                None
            },
        }
    }

    async fn parent_of(
        &self,
        http: &Http,
        guild: GuildId,
        channel: GenericChannelId,
    ) -> Option<Option<u64>> {
        if let Some(parent) = self.parents.get(&channel).await {
            return Some(parent);
        }

        match channel.to_channel(http, Some(guild)).await {
            Ok(found) => {
                let parent = match found {
                    Channel::GuildThread(thread) => Some(thread.parent_id.get()),
                    Channel::GuildViewable(_)
                    | Channel::GuildObfuscated(_)
                    | Channel::Private(_) => None,
                };
                self.parents.insert(channel, parent).await;
                Some(parent)
            },
            Err(e) => {
                warn!(channel_id = %channel, error = %e, "failed to resolve channel parent; skipping XP");
                None
            },
        }
    }
}
