use std::sync::Arc;

use serenity::secrets::SecretString;
use sqlx::{PgConnection, PgExecutor, PgPool, Postgres, Transaction};
use zayden_app::applications::Slot;
use zayden_app::config::{Area, Field, GuildSettings, Shown, changes};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;
use zayden_app::role_grants::{self, RuleRef, Source};

use crate::error::{CountingError, Result};
use crate::sequence::Sequence;
use crate::system::NumberSystem;

pub const FREE_CHANNELS: i64 = 1;
pub const PRO_CHANNELS: i64 = 5;
pub const MAX_BYPASS_ROLES: usize = 25;

pub(crate) const fn area(channel_id: i64) -> Area {
    Area::new("Counting").channel(channel_id)
}

pub async fn disable_deleted(pool: &PgPool, channel_id: i64) -> Result<bool> {
    let changed = sqlx::query!(
        "UPDATE counting_channels SET enabled = FALSE WHERE channel_id = $1 AND enabled",
        channel_id
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(changed > 0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelConfig {
    pub channel_id: i64,
    pub guild_id: i64,
    pub consecutive: u8,
    pub talking: bool,
    pub ignore_bots: bool,
    pub math: bool,
    pub fail_role_id: Option<i64>,
    pub fail_role_secs: i32,
    pub system: NumberSystem,
    pub sequence: Sequence,
    pub delete_wrong: bool,
    pub cooldown_secs: i32,
    pub checkpoint_every: i64,
    pub bypass_role_ids: Vec<i64>,
    pub webhook: bool,
    pub render_math: bool,
    pub goal: Option<i64>,
    pub topic: bool,
    pub easter_eggs: bool,
    pub last_counter_role_id: Option<i64>,
    pub ruiner_role_id: Option<i64>,
    pub timeout: Option<TimeoutRole>,
    pub global_listed: bool,
}

impl ChannelConfig {
    #[must_use]
    pub fn shown(&self) -> Vec<Field> {
        let minutes = |secs: i32| format!("{} min", secs / 60);
        let cooldown = if self.cooldown_secs > 0 {
            Shown::seconds(self.cooldown_secs)
        } else {
            Shown::plain("off")
        };
        let checkpoint = if self.checkpoint_every > 0 {
            Shown::plain(self.checkpoint_every)
        } else {
            Shown::plain("off")
        };
        let goal = self
            .goal
            .filter(|goal| *goal > 0)
            .map_or_else(|| Shown::plain("none"), Shown::plain);
        let timeout = self.timeout.map_or_else(
            || Shown::plain("none"),
            |timeout| {
                Shown::plain(format_args!(
                    "after {} ruins in {}, for {}",
                    timeout.fails,
                    minutes(timeout.window_secs),
                    minutes(timeout.secs)
                ))
            },
        );

        vec![
            ("Consecutive", Shown::plain(self.consecutive)),
            ("Cooldown", cooldown),
            ("Checkpoint every", checkpoint),
            ("Allow chatting after the number", Shown::switch(self.talking)),
            ("Ignore bot messages", Shown::switch(self.ignore_bots)),
            ("Accept math expressions", Shown::switch(self.math)),
            ("Delete wrong counts and non-counts", Shown::switch(self.delete_wrong)),
            ("Reply with an image of math counts", Shown::switch(self.render_math)),
            (
                "Show next number and goal in the channel topic",
                Shown::switch(self.topic),
            ),
            ("Milestone reactions", Shown::switch(self.easter_eggs)),
            (
                "Show this channel on global leaderboards",
                Shown::switch(self.global_listed),
            ),
            ("Goal", goal),
            ("Fail role", Shown::role(self.fail_role_id)),
            ("Fail role time", Shown::plain(minutes(self.fail_role_secs))),
            ("Last counter role", Shown::role(self.last_counter_role_id)),
            ("Ruiner role", Shown::role(self.ruiner_role_id)),
            ("Timeout role", Shown::role(self.timeout.map(|role| role.role_id))),
            ("Timeout", timeout),
            ("Bypass roles", Shown::roles(&self.bypass_role_ids)),
            ("Repost counts through a webhook", Shown::switch(self.webhook)),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeoutRole {
    pub role_id: i64,
    pub fails: i16,
    pub window_secs: i32,
    pub secs: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UniqueRoleKind {
    LastCounter,
    Ruiner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RulesPatch {
    pub consecutive: Option<i64>,
    pub talking: Option<bool>,
    pub ignore_bots: Option<bool>,
    pub math: Option<bool>,
    pub delete_wrong: Option<bool>,
    pub cooldown_secs: Option<i64>,
    pub checkpoint_every: Option<i64>,
    pub render_math: Option<bool>,
    pub topic: Option<bool>,
    pub easter_eggs: Option<bool>,
    pub global_listed: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct WebhookCreds {
    pub id: i64,
    pub token: SecretString,
}

fn creds(id: Option<i64>, token: Option<String>) -> Option<WebhookCreds> {
    Some(WebhookCreds {
        id: id?,
        token: SecretString::new(Arc::from(token?.as_str())),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    New,
    Reenabled,
    AlreadyOn,
}

pub struct ConfigRow {
    pub channel_id: i64,
    pub guild_id: i64,
    pub consecutive: i16,
    pub talking: bool,
    pub ignore_bots: bool,
    pub math: bool,
    pub fail_role_id: Option<i64>,
    pub fail_role_secs: i32,
    pub system: String,
    pub sequence: String,
    pub start: i64,
    pub step: i64,
    pub delete_wrong: bool,
    pub cooldown_secs: i32,
    pub fail_action: String,
    pub checkpoint_every: i64,
    pub bypass_role_ids: Vec<i64>,
    pub webhook: bool,
    pub render_math: bool,
    pub goal: Option<i64>,
    pub topic: bool,
    pub easter_eggs: bool,
    pub last_counter_role_id: Option<i64>,
    pub ruiner_role_id: Option<i64>,
    pub timeout_role_id: Option<i64>,
    pub timeout_fails: i16,
    pub timeout_window_secs: i32,
    pub timeout_secs: i32,
    pub global_listed: bool,
}

#[must_use]
pub fn config_of(row: ConfigRow) -> Option<ChannelConfig> {
    let system = NumberSystem::from_db(&row.system)?;
    Some(ChannelConfig {
        system,
        sequence: Sequence::from_db(&row.sequence, row.start, row.step)
            .unwrap_or(Sequence::Step { start: row.start, step: row.step }),
        delete_wrong: row.delete_wrong,
        cooldown_secs: row.cooldown_secs,
        checkpoint_every: if row.fail_action == "checkpoint" {
            row.checkpoint_every
        } else {
            0
        },
        bypass_role_ids: row.bypass_role_ids,
        webhook: row.webhook,
        render_math: row.render_math,
        channel_id: row.channel_id,
        guild_id: row.guild_id,
        consecutive: u8::try_from(row.consecutive).unwrap_or(1),
        talking: row.talking,
        ignore_bots: row.ignore_bots,
        math: row.math,
        fail_role_id: row.fail_role_id,
        fail_role_secs: row.fail_role_secs,
        goal: row.goal,
        topic: row.topic,
        easter_eggs: row.easter_eggs,
        global_listed: row.global_listed,
        last_counter_role_id: row.last_counter_role_id,
        ruiner_role_id: row.ruiner_role_id,
        timeout: row.timeout_role_id.map(|role_id| TimeoutRole {
            role_id,
            fails: row.timeout_fails,
            window_secs: row.timeout_window_secs,
            secs: row.timeout_secs,
        }),
    })
}

pub async fn load(
    executor: impl PgExecutor<'_>,
    channel_id: i64,
) -> Result<Option<ChannelConfig>> {
    let row = sqlx::query_as!(
        ConfigRow,
        "SELECT channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math,
            goal, topic, easter_eggs, last_counter_role_id, ruiner_role_id, timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs, global_listed
        FROM counting_channels WHERE channel_id = $1 AND enabled",
        channel_id
    )
    .fetch_optional(executor)
    .await?;
    Ok(row.and_then(|row| {
        let channel_id = row.channel_id;
        let config = config_of(row);
        if config.is_none() {
            tracing::warn!(
                channel_id,
                "counting channel has an unknown number system"
            );
        }
        config
    }))
}

pub async fn list(pool: &PgPool, guild_id: i64) -> Result<Vec<ChannelConfig>> {
    let rows = sqlx::query_as!(
        ConfigRow,
        "SELECT channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math,
            goal, topic, easter_eggs, last_counter_role_id, ruiner_role_id, timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs, global_listed
        FROM counting_channels WHERE guild_id = $1 AND enabled
        ORDER BY created_at, channel_id",
        guild_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().filter_map(config_of).collect())
}

async fn begin(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<(Transaction<'static, Postgres>, Option<ChannelConfig>)> {
    let mut tx = pool.begin().await?;
    area(channel_id).lock(&mut tx, guild_id).await?;
    let old = load(&mut *tx, channel_id).await?;
    Ok((tx, old))
}

async fn commit(
    mut tx: Transaction<'static, Postgres>,
    old: Option<ChannelConfig>,
    row: ConfigRow,
    by: Editor,
) -> Result<ChannelConfig> {
    let new = config_of(row).ok_or(CountingError::NotCountingChannel)?;
    if let Some(old) = old {
        let lines = changes(&old.shown(), &new.shown());
        area(new.channel_id).log(&mut tx, new.guild_id, by, &lines).await?;
    }
    tx.commit().await?;
    Ok(new)
}

async fn log_switch(
    conn: &mut PgConnection,
    guild_id: i64,
    channel_id: i64,
    on: bool,
    by: Editor,
) -> sqlx::Result<()> {
    let field = |on| [("Counting", Shown::switch(on))];
    let lines = changes(&field(!on), &field(on));
    area(channel_id).log(conn, guild_id, by, &lines).await
}

pub async fn add_channel(
    pool: &PgPool,
    slot: Slot,
    guild_id: i64,
    channel_id: i64,
    pro: bool,
    by: Editor,
) -> Result<Added> {
    let mut tx = pool.begin().await?;
    area(channel_id).lock(&mut tx, guild_id).await?;
    ensure_guild(&mut *tx, guild_id).await?;
    sqlx::query!("SELECT id FROM guilds WHERE id = $1 FOR NO KEY UPDATE", guild_id)
        .fetch_one(&mut *tx)
        .await?;

    let existing = sqlx::query!(
        "SELECT guild_id, enabled FROM counting_channels WHERE channel_id = $1",
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(row) = &existing {
        if row.guild_id != guild_id {
            return Err(CountingError::NotCountingChannel);
        }
        if row.enabled {
            tx.commit().await?;
            return Ok(Added::AlreadyOn);
        }
    }

    let count = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "count!" FROM counting_channels WHERE guild_id = $1 AND enabled"#,
        guild_id
    )
    .fetch_one(&mut *tx)
    .await?;
    let limit = if pro { PRO_CHANNELS } else { FREE_CHANNELS };
    if count >= limit {
        return Err(if pro {
            CountingError::ChannelLimit
        } else {
            CountingError::ChannelLimitFree
        });
    }

    sqlx::query!(
        "INSERT INTO counting_channels (channel_id, guild_id, slot) VALUES ($2, $1, $3)
        ON CONFLICT (channel_id) DO UPDATE SET enabled = TRUE
        WHERE counting_channels.guild_id = EXCLUDED.guild_id",
        guild_id,
        channel_id,
        slot.as_str()
    )
    .execute(&mut *tx)
    .await?;
    log_switch(&mut tx, guild_id, channel_id, true, by).await?;
    tx.commit().await?;
    Ok(if existing.is_some() { Added::Reenabled } else { Added::New })
}

pub async fn remove_channel(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    by: Editor,
) -> Result<bool> {
    let mut tx = pool.begin().await?;
    area(channel_id).lock(&mut tx, guild_id).await?;
    let changed = sqlx::query!(
        "UPDATE counting_channels SET enabled = FALSE, webhook = FALSE
        WHERE guild_id = $1 AND channel_id = $2 AND enabled",
        guild_id,
        channel_id
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if changed > 0 {
        log_switch(&mut tx, guild_id, channel_id, false, by).await?;
    }
    tx.commit().await?;
    Ok(changed > 0)
}

pub async fn update_rules(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    patch: RulesPatch,
    by: Editor,
) -> Result<ChannelConfig> {
    let consecutive = patch
        .consecutive
        .map(|value| {
            i16::try_from(value)
                .ok()
                .filter(|value| (0..=10).contains(value))
                .ok_or(CountingError::InvalidConsecutive)
        })
        .transpose()?;
    let cooldown = patch
        .cooldown_secs
        .map(|value| {
            i32::try_from(value)
                .ok()
                .filter(|value| (0..=86_400).contains(value))
                .ok_or(CountingError::InvalidCooldown)
        })
        .transpose()?;
    let checkpoint = patch
        .checkpoint_every
        .map(|value| {
            Some(value)
                .filter(|value| (0..=1_000_000).contains(value))
                .ok_or(CountingError::InvalidCheckpoint)
        })
        .transpose()?;
    let (mut tx, old) = begin(pool, guild_id, channel_id).await?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET
            run_solo = counting_channels.run_solo OR COALESCE($3, counting_channels.consecutive) = 0,
            run_no_fail = counting_channels.run_no_fail OR (CASE WHEN $9::bigint IS NULL THEN counting_channels.fail_action
                WHEN $9 > 0 THEN 'checkpoint' ELSE 'reset' END) = 'checkpoint',
            global_listed = COALESCE($13, global_listed),
            consecutive = COALESCE($3, consecutive),
            talking = COALESCE($4, talking),
            ignore_bots = COALESCE($5, ignore_bots),
            math = COALESCE($6, math),
            delete_wrong = COALESCE($7, delete_wrong),
            cooldown_secs = COALESCE($8, cooldown_secs),
            checkpoint_every = COALESCE($9, checkpoint_every),
            render_math = COALESCE($10, render_math),
            topic = COALESCE($11, topic),
            easter_eggs = COALESCE($12, easter_eggs),
            fail_action = CASE WHEN $9::bigint IS NULL THEN fail_action
                WHEN $9 > 0 THEN 'checkpoint' ELSE 'reset' END
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math,
            goal, topic, easter_eggs, last_counter_role_id, ruiner_role_id, timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs, global_listed",
        guild_id,
        channel_id,
        consecutive,
        patch.talking,
        patch.ignore_bots,
        patch.math,
        patch.delete_wrong,
        cooldown,
        checkpoint,
        patch.render_math,
        patch.topic,
        patch.easter_eggs,
        patch.global_listed
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    commit(tx, old, row, by).await
}

pub async fn set_fail_role(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    role_id: Option<i64>,
    minutes: i64,
    by: Editor,
) -> Result<ChannelConfig> {
    let secs = i32::try_from(minutes)
        .ok()
        .filter(|minutes| (0..=43_200).contains(minutes))
        .and_then(|minutes| minutes.checked_mul(60))
        .ok_or(CountingError::InvalidDuration)?;
    let (mut tx, old) = begin(pool, guild_id, channel_id).await?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET fail_role_id = $3, fail_role_secs = $4
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math,
            goal, topic, easter_eggs, last_counter_role_id, ruiner_role_id, timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs, global_listed",
        guild_id,
        channel_id,
        role_id,
        secs
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    commit(tx, old, row, by).await
}

pub async fn set_goal(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    goal: Option<i64>,
    by: Editor,
) -> Result<ChannelConfig> {
    if goal.is_some_and(|goal| goal < 1) {
        return Err(CountingError::GoalBehind);
    }
    let (mut tx, old) = begin(pool, guild_id, channel_id).await?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET goal = $3
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
            AND ($3::bigint IS NULL OR $3 > idx)
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math,
            goal, topic, easter_eggs, last_counter_role_id, ruiner_role_id, timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs, global_listed",
        guild_id,
        channel_id,
        goal
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(row) = row {
        return commit(tx, old, row, by).await;
    }
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS(
            SELECT 1 FROM counting_channels WHERE guild_id = $1 AND channel_id = $2 AND enabled
        ) AS "exists!""#,
        guild_id,
        channel_id
    )
    .fetch_one(&mut *tx)
    .await?;
    Err(if exists {
        CountingError::GoalBehind
    } else {
        CountingError::NotCountingChannel
    })
}

pub async fn clear_goal_if(
    pool: &PgPool,
    channel_id: i64,
    goal: i64,
) -> Result<bool> {
    let changed = sqlx::query!(
        "UPDATE counting_channels SET goal = NULL WHERE channel_id = $1 AND goal = $2",
        channel_id,
        goal
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(changed == 1)
}

pub async fn set_unique_role(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    which: UniqueRoleKind,
    role_id: Option<i64>,
    by: Editor,
) -> Result<ChannelConfig> {
    let (mut tx, before) = begin(pool, guild_id, channel_id).await?;
    let previous = sqlx::query!(
        "SELECT last_counter_role_id, ruiner_role_id FROM counting_channels
        WHERE guild_id = $1 AND channel_id = $2 AND enabled FOR UPDATE",
        guild_id,
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    let last_counter = which == UniqueRoleKind::LastCounter;
    let old = if last_counter {
        previous.last_counter_role_id
    } else {
        previous.ruiner_role_id
    };
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET
            last_counter_role_id = CASE WHEN $3 THEN $4 ELSE last_counter_role_id END,
            ruiner_role_id = CASE WHEN $3 THEN ruiner_role_id ELSE $4 END
        WHERE guild_id = $1 AND channel_id = $2
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math,
            goal, topic, easter_eggs, last_counter_role_id, ruiner_role_id, timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs, global_listed",
        guild_id,
        channel_id,
        last_counter,
        role_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if let Some(old) = old.filter(|old| Some(*old) != role_id) {
        release_if_unused(&mut tx, channel_id, old).await?;
    }
    commit(tx, before, row, by).await
}

// Migration 0098 wrote the same text for the holders it copied.
fn unique_rule(channel_id: i64, role_id: i64) -> String {
    format!("unique:{channel_id}:{role_id}")
}

async fn unique_role_use(
    tx: &mut Transaction<'_, Postgres>,
    channel_id: i64,
    role_id: i64,
) -> Result<Option<(i64, Slot, bool)>> {
    let channel = sqlx::query!(
        "SELECT guild_id, slot FROM counting_channels WHERE channel_id = $1
        FOR NO KEY UPDATE",
        channel_id
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(channel) = channel else {
        return Ok(None);
    };
    let Ok(slot) = channel.slot.parse::<Slot>() else {
        return Ok(None);
    };
    let used = sqlx::query_scalar!(
        r#"SELECT EXISTS(
            SELECT 1 FROM counting_rules
            WHERE channel_id = $1 AND action_kind = 'unique_role' AND role_id = $2
            UNION ALL
            SELECT 1 FROM counting_channels
            WHERE channel_id = $1 AND $2 IN (last_counter_role_id, ruiner_role_id)
        ) AS "used!""#,
        channel_id,
        role_id
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(Some((channel.guild_id, slot, used)))
}

/// Makes `user_id` the only holder of a channel's unique role, if the channel still
/// has that role.
pub async fn set_unique_holder(
    pool: &PgPool,
    channel_id: i64,
    role_id: i64,
    user_id: i64,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let Some((guild, slot, true)) =
        unique_role_use(&mut tx, channel_id, role_id).await?
    else {
        return Ok(());
    };
    let rule = unique_rule(channel_id, role_id);
    let rule = RuleRef { guild, slot, source: Source::Counting, rule: &rule };
    role_grants::set_holders(&mut tx, rule, role_id, &[user_id]).await?;
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn release_if_unused(
    tx: &mut Transaction<'_, Postgres>,
    channel_id: i64,
    role_id: i64,
) -> Result<()> {
    let Some((guild, slot, false)) =
        unique_role_use(tx, channel_id, role_id).await?
    else {
        return Ok(());
    };
    let rule = unique_rule(channel_id, role_id);
    let rule = RuleRef { guild, slot, source: Source::Counting, rule: &rule };
    role_grants::release(tx, rule).await?;
    Ok(())
}

pub async fn set_timeout_role(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    role: Option<TimeoutRole>,
    by: Editor,
) -> Result<ChannelConfig> {
    if let Some(role) = role
        && !((1..=50).contains(&role.fails)
            && (60..=2_592_000).contains(&role.window_secs)
            && (60..=2_592_000).contains(&role.secs))
    {
        return Err(CountingError::InvalidTimeoutRole);
    }
    let (mut tx, old) = begin(pool, guild_id, channel_id).await?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET
            timeout_role_id = $3,
            timeout_fails = COALESCE($4, timeout_fails),
            timeout_window_secs = COALESCE($5, timeout_window_secs),
            timeout_secs = COALESCE($6, timeout_secs)
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math,
            goal, topic, easter_eggs, last_counter_role_id, ruiner_role_id, timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs, global_listed",
        guild_id,
        channel_id,
        role.map(|role| role.role_id),
        role.map(|role| role.fails),
        role.map(|role| role.window_secs),
        role.map(|role| role.secs)
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    commit(tx, old, row, by).await
}

pub async fn add_bypass_role(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    role_id: i64,
    by: Editor,
) -> Result<ChannelConfig> {
    let (mut tx, old) = begin(pool, guild_id, channel_id).await?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET bypass_role_ids = array_append(bypass_role_ids, $3)
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
            AND NOT ($3 = ANY(bypass_role_ids)) AND cardinality(bypass_role_ids) < 25
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math,
            goal, topic, easter_eggs, last_counter_role_id, ruiner_role_id, timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs, global_listed",
        guild_id,
        channel_id,
        role_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(row) = row {
        return commit(tx, old, row, by).await;
    }
    let config = old
        .filter(|config| config.guild_id == guild_id)
        .ok_or(CountingError::NotCountingChannel)?;
    if config.bypass_role_ids.contains(&role_id) {
        Ok(config)
    } else {
        Err(CountingError::BypassRoleLimit)
    }
}

pub async fn remove_bypass_role(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    role_id: i64,
    by: Editor,
) -> Result<ChannelConfig> {
    let (mut tx, old) = begin(pool, guild_id, channel_id).await?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET bypass_role_ids = array_remove(bypass_role_ids, $3)
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math,
            goal, topic, easter_eggs, last_counter_role_id, ruiner_role_id, timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs, global_listed",
        guild_id,
        channel_id,
        role_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    commit(tx, old, row, by).await
}

pub async fn webhook_creds(
    pool: &PgPool,
    channel_id: i64,
) -> Result<Option<WebhookCreds>> {
    let row = sqlx::query!(
        "SELECT w.webhook_id, w.token FROM counting_webhooks w
        JOIN counting_channels c ON c.channel_id = w.channel_id
        WHERE w.channel_id = $1 AND c.enabled AND c.webhook",
        channel_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|row| creds(Some(row.webhook_id), Some(row.token))))
}

pub async fn stored_webhook(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
) -> Result<Option<WebhookCreds>> {
    let row = sqlx::query!(
        r#"SELECT w.webhook_id AS "webhook_id?", w.token AS "token?"
        FROM counting_channels c
        LEFT JOIN counting_webhooks w ON w.channel_id = c.channel_id
        WHERE c.guild_id = $1 AND c.channel_id = $2 AND c.enabled"#,
        guild_id,
        channel_id
    )
    .fetch_optional(pool)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    Ok(creds(row.webhook_id, row.token))
}

pub async fn enable_webhook(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    new_creds: Option<(i64, &str)>,
    by: Editor,
) -> Result<(ChannelConfig, bool)> {
    let (mut tx, old) = begin(pool, guild_id, channel_id).await?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET webhook = TRUE
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math,
            goal, topic, easter_eggs, last_counter_role_id, ruiner_role_id, timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs, global_listed",
        guild_id,
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    let inserted = if let Some((id, token)) = new_creds {
        sqlx::query!(
            "INSERT INTO counting_webhooks (channel_id, webhook_id, token)
            VALUES ($1, $2, $3) ON CONFLICT (channel_id) DO NOTHING",
            channel_id,
            id,
            token
        )
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1
    } else {
        false
    };
    Ok((commit(tx, old, row, by).await?, inserted))
}

pub async fn disable_webhook(
    pool: &PgPool,
    guild_id: i64,
    channel_id: i64,
    by: Editor,
) -> Result<(ChannelConfig, Option<WebhookCreds>)> {
    let (mut tx, before) = begin(pool, guild_id, channel_id).await?;
    let row = sqlx::query_as!(
        ConfigRow,
        "UPDATE counting_channels SET webhook = FALSE
        WHERE guild_id = $1 AND channel_id = $2 AND enabled
        RETURNING channel_id, guild_id, consecutive, talking, ignore_bots, math, fail_role_id, fail_role_secs,
            system, sequence, start, step, delete_wrong, cooldown_secs, fail_action, checkpoint_every, bypass_role_ids, webhook, render_math,
            goal, topic, easter_eggs, last_counter_role_id, ruiner_role_id, timeout_role_id, timeout_fails, timeout_window_secs, timeout_secs, global_listed",
        guild_id,
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CountingError::NotCountingChannel)?;
    let old = sqlx::query!(
        "DELETE FROM counting_webhooks WHERE channel_id = $1 RETURNING webhook_id, token",
        channel_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    Ok((
        commit(tx, before, row, by).await?,
        old.and_then(|old| creds(Some(old.webhook_id), Some(old.token))),
    ))
}

pub async fn take_webhook(
    pool: &PgPool,
    channel_id: i64,
) -> Result<Option<WebhookCreds>> {
    let old = sqlx::query!(
        "DELETE FROM counting_webhooks WHERE channel_id = $1 RETURNING webhook_id, token",
        channel_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(old.and_then(|old| creds(Some(old.webhook_id), Some(old.token))))
}

pub async fn drop_broken_webhook(
    pool: &PgPool,
    channel_id: i64,
    webhook_id: i64,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let deleted = sqlx::query!(
        "DELETE FROM counting_webhooks WHERE channel_id = $1 AND webhook_id = $2",
        channel_id,
        webhook_id
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if deleted > 0 {
        sqlx::query!(
            "UPDATE counting_channels SET webhook = FALSE WHERE channel_id = $1",
            channel_id
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub struct ConfigCache {
    cache: GuildSettings<i64, Option<Arc<ChannelConfig>>>,
}

impl ConfigCache {
    #[must_use]
    pub fn new() -> Self {
        Self { cache: GuildSettings::new(50_000) }
    }

    pub async fn get(
        &self,
        pool: &PgPool,
        channel_id: i64,
    ) -> Result<Option<Arc<ChannelConfig>>> {
        if let Some(cached) = self.cache.get(&channel_id).await {
            return Ok(cached);
        }

        let config = load(pool, channel_id).await?.map(Arc::new);
        self.cache.insert(channel_id, config.clone()).await;
        Ok(config)
    }

    pub async fn invalidate(&self, channel_id: i64) {
        self.cache.invalidate(&channel_id).await;
    }
}

impl Default for ConfigCache {
    fn default() -> Self {
        Self::new()
    }
}
