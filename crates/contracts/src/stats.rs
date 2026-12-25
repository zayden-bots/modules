use async_trait::async_trait;
use serenity::all::{GuildId, UserId};
use sqlx::{Connection, PgConnection};
use tracing::warn;
use zayden_app::applications::Slot;
use zayden_app::stats::{self, Bump};
use zayden_core::{Capabilities, FormatNum, Scope, as_i64, as_u64};

use crate::ContractError;

/// A stat that guild rules can refer to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatInfo {
    pub key: &'static str,
    pub label: &'static str,
    /// Text before a value, such as `"Level "`.
    pub prefix: &'static str,
    /// Text after a value, such as `" counts"`.
    pub suffix: &'static str,
    /// The value is only ever 0 or 1, so the label says it all.
    pub flag: bool,
}

impl StatInfo {
    #[must_use]
    pub fn describe(&self, value: i64) -> String {
        if self.flag {
            return self.label.to_owned();
        }
        format!("{}{}{}", self.prefix, value.format(), self.suffix)
    }
}

/// One stat of one guild.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatRef<'a> {
    pub slot: Slot,
    pub guild: GuildId,
    pub stat: &'a str,
}

/// Reads members' current values of a module's stats.
#[async_trait]
pub trait StatSource: Send + Sync {
    fn stats(&self) -> &'static [StatInfo];

    async fn value(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        user: UserId,
    ) -> Result<i64, ContractError>;

    /// Members with at least `min`, by user id, after `after`.
    async fn at_least(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        min: i64,
        after: i64,
        limit: i64,
    ) -> Result<Vec<(UserId, i64)>, ContractError>;
}

/// The all-time values in `stat_values`.
#[derive(Debug, Clone, Copy)]
pub struct LedgerStats(pub &'static [StatInfo]);

#[async_trait]
impl StatSource for LedgerStats {
    fn stats(&self) -> &'static [StatInfo] {
        self.0
    }

    async fn value(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        user: UserId,
    ) -> Result<i64, ContractError> {
        let (guild, user) = (as_i64(of.guild.get()), as_i64(user.get()));
        Ok(stats::total(conn, of.slot, guild, of.stat, user).await?)
    }

    async fn at_least(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        min: i64,
        after: i64,
        limit: i64,
    ) -> Result<Vec<(UserId, i64)>, ContractError> {
        let guild = as_i64(of.guild.get());
        let rows = stats::at_least(conn, of.slot, guild, of.stat, min, after, limit)
            .await?;
        Ok(rows
            .into_iter()
            .map(|(user, value)| (UserId::new(as_u64(user)), value))
            .collect())
    }
}

/// A member's all-time value went up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatChange {
    pub slot: Slot,
    pub guild: GuildId,
    pub user: UserId,
    pub stat: String,
    pub value: i64,
}

#[async_trait]
pub trait StatListener: Send + Sync {
    /// Whether `on_stat` may have something to do. Called inside transactions, so it
    /// answers from a cache and says yes when unsure.
    async fn watches(&self, slot: Slot, guild: GuildId, stat: &str) -> bool;

    async fn on_stat(
        &self,
        conn: &mut PgConnection,
        ev: &StatChange,
    ) -> Result<(), ContractError>;
}

/// Whether a listener may want the stat, so a module can skip reading a value
/// nobody asks for.
pub async fn watched(
    caps: &Capabilities,
    slot: Slot,
    guild: GuildId,
    stat: &str,
) -> bool {
    let scope = Scope::new(Some(guild), slot);
    for (_, listener) in caps.all::<dyn StatListener>(scope).await {
        if listener.watches(slot, guild, stat).await {
            return true;
        }
    }
    false
}

/// Adds to stats and tells the listeners. `key` names what happened; the same key
/// counts once. Call it once per transaction with every bump, so concurrent
/// transactions lock rows in the same order.
pub async fn record(
    conn: &mut PgConnection,
    caps: &Capabilities,
    slot: Slot,
    guild: Option<GuildId>,
    key: &str,
    bumps: &[Bump],
) -> Result<(), ContractError> {
    let guild_id = guild.map(|guild| as_i64(guild.get()));
    let totals = stats::bump(conn, slot, guild_id, key, bumps).await?;
    let Some(guild) = guild else {
        return Ok(());
    };
    let changes: Vec<_> = totals
        .into_iter()
        .map(|total| StatChange {
            slot,
            guild,
            user: UserId::new(as_u64(total.user)),
            stat: total.stat,
            value: total.value,
        })
        .collect();
    notify(conn, caps, slot, guild, &changes).await
}

/// Runs each listener in its own savepoint; a failure is logged and undone without
/// touching the caller's work.
pub async fn notify(
    conn: &mut PgConnection,
    caps: &Capabilities,
    slot: Slot,
    guild: GuildId,
    changes: &[StatChange],
) -> Result<(), ContractError> {
    if changes.is_empty() {
        return Ok(());
    }
    let listeners =
        caps.all::<dyn StatListener>(Scope::new(Some(guild), slot)).await;
    for (module, listener) in &listeners {
        for change in changes {
            if !listener.watches(slot, guild, &change.stat).await {
                continue;
            }
            let mut sp = conn.begin().await?;
            match listener.on_stat(&mut sp, change).await {
                Ok(()) => sp.commit().await?,
                Err(error) => {
                    warn!(
                        module,
                        %error,
                        user_id = %change.user,
                        stat = change.stat,
                        "stat listener failed; rolled back"
                    );
                    sp.rollback().await?;
                },
            }
        }
    }
    Ok(())
}
