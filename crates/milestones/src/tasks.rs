use std::sync::Arc;

use contracts::{StatRef, StatSource};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serenity::all::{GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::tasks::{NewTask, ScheduledTasks};
use zayden_core::{Capabilities, Scope, as_i64, as_u64};

use crate::engine::Rules;
use crate::error::Result;

pub const SYNC: &str = "milestones_sync";
pub const MEMBER: &str = "milestones_member";
pub const KINDS: &[&str] = &[SYNC, MEMBER];

const PAGE: i64 = 500;
const RETRY: SignedDuration = SignedDuration::from_mins(1);
const MAX_RETRIES: u32 = 5;
/// A server can lower its account age, so nobody waits longer for the next look.
const LOOK_AGAIN: SignedDuration = SignedDuration::from_hours(24);

/// Gives a stat's roles to everyone who already reached them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPayload {
    pub guild: i64,
    pub stat: String,
    /// Members up to this user id are done.
    #[serde(default)]
    pub after: i64,
    #[serde(default)]
    pub attempt: u32,
}

impl SyncPayload {
    #[must_use]
    pub fn all(guild: i64, stat: &str) -> Self {
        Self { guild, stat: stat.to_owned(), after: 0, attempt: 0 }
    }
}

/// Looks at one member again, whose account was too young before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberPayload {
    pub guild: i64,
    pub user: i64,
    pub stat: String,
    #[serde(default)]
    pub attempt: u32,
}

async fn queue(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    kind: &'static str,
    key: String,
    run_at: Timestamp,
    payload: &(impl Serialize + Sync),
) -> sqlx::Result<()> {
    let payload = serde_json::to_value(payload)
        .map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
    let task = NewTask { kind, key, run_at, payload };
    ScheduledTasks::upsert_for_guild(conn, guild, slot, &task).await?;
    Ok(())
}

/// Every page has its own key, so a sync that starts over is not lost to one that is
/// half done.
pub async fn queue_sync(
    conn: &mut PgConnection,
    slot: Slot,
    payload: &SyncPayload,
    run_at: Timestamp,
) -> sqlx::Result<()> {
    let SyncPayload { guild, stat, after, .. } = payload;
    let key = format!("milestones:{guild}:{}:{stat}:{after}", slot.as_str());
    queue(conn, *guild, slot, SYNC, key, run_at, payload).await
}

/// Looks at everyone in the guild again, for every bot. Call it when the server's
/// account age went down, so those it lets in don't wait for their own turn.
pub async fn resync_guild(conn: &mut PgConnection, guild: i64) -> sqlx::Result<()> {
    let rules = sqlx::query!(
        "SELECT DISTINCT slot, stat FROM milestone_rules
         WHERE guild_id = $1 ORDER BY slot, stat",
        guild
    )
    .fetch_all(&mut *conn)
    .await?;
    for rule in rules {
        if let Ok(slot) = rule.slot.parse::<Slot>() {
            let payload = SyncPayload::all(guild, &rule.stat);
            queue_sync(conn, slot, &payload, Timestamp::now()).await?;
        }
    }
    Ok(())
}

/// When to look at a member again whose account is old enough at `old_enough`.
pub(crate) fn next_look(old_enough: Timestamp, now: Timestamp) -> Timestamp {
    old_enough.min(now.checked_add(LOOK_AGAIN).unwrap_or(Timestamp::MAX))
}

pub(crate) async fn queue_member(
    conn: &mut PgConnection,
    slot: Slot,
    payload: &MemberPayload,
    run_at: Timestamp,
) -> sqlx::Result<()> {
    let MemberPayload { guild, user, stat, .. } = payload;
    let key = format!("milestones:{guild}:{}:{stat}:member:{user}", slot.as_str());
    queue(conn, *guild, slot, MEMBER, key, run_at, payload).await
}

async fn source(
    caps: &Capabilities,
    of: StatRef<'_>,
) -> Option<Arc<dyn StatSource>> {
    caps.all::<dyn StatSource>(Scope::new(Some(of.guild), of.slot))
        .await
        .into_iter()
        .map(|(_, source)| source)
        .find(|source| source.stats().iter().any(|info| info.key == of.stat))
}

/// One page; queues the next one in the same transaction.
pub async fn sync(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    payload: &SyncPayload,
) -> Result<()> {
    let guild = GuildId::new(as_u64(payload.guild));
    let of = StatRef { slot, guild, stat: &payload.stat };
    let Some(source) = source(caps, of).await else {
        return Ok(());
    };

    let mut tx = pool.begin().await?;
    let Some(rules) = Rules::lock(&mut tx, of).await? else {
        return Ok(());
    };
    let members: Vec<_> = source
        .at_least(&mut tx, of, rules.lowest(), payload.after, PAGE)
        .await?
        .into_iter()
        .map(|(user, value)| (as_i64(user.get()), value))
        .collect();
    rules.apply(&mut tx, &members, Timestamp::now()).await?;

    if let Some((after, _)) = members.last()
        && i64::try_from(members.len()).is_ok_and(|count| count >= PAGE)
    {
        let next = SyncPayload { after: *after, attempt: 0, ..payload.clone() };
        queue_sync(&mut tx, slot, &next, Timestamp::now()).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn member(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    payload: &MemberPayload,
) -> Result<()> {
    let guild = GuildId::new(as_u64(payload.guild));
    let of = StatRef { slot, guild, stat: &payload.stat };
    let Some(source) = source(caps, of).await else {
        return Ok(());
    };

    let mut tx = pool.begin().await?;
    let Some(rules) = Rules::lock(&mut tx, of).await? else {
        return Ok(());
    };
    let user = UserId::new(as_u64(payload.user));
    let value = source.value(&mut tx, of, user).await?;
    rules.apply(&mut tx, &[(payload.user, value)], Timestamp::now()).await?;
    tx.commit().await?;
    Ok(())
}

fn retry_at() -> Timestamp {
    Timestamp::now().checked_add(RETRY).unwrap_or(Timestamp::MAX)
}

/// The task poller drops failed tasks, so they queue themselves again.
pub(crate) async fn run_sync(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    mut payload: SyncPayload,
) -> Result<()> {
    let Err(error) = sync(pool, caps, slot, &payload).await else {
        return Ok(());
    };
    if payload.attempt < MAX_RETRIES {
        payload.attempt += 1;
        let mut conn = pool.acquire().await?;
        queue_sync(&mut conn, slot, &payload, retry_at()).await?;
    }
    Err(error)
}

pub(crate) async fn run_member(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    mut payload: MemberPayload,
) -> Result<()> {
    let Err(error) = member(pool, caps, slot, &payload).await else {
        return Ok(());
    };
    if payload.attempt < MAX_RETRIES {
        payload.attempt += 1;
        let mut conn = pool.acquire().await?;
        queue_member(&mut conn, slot, &payload, retry_at()).await?;
    }
    Err(error)
}
