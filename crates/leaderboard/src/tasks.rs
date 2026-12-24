use std::sync::Arc;

use contracts::eligibility::RewardRules;
use contracts::{BoardDef, BoardProvider};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serenity::all::GuildId;
use sqlx::{PgConnection, PgPool};
use tokio::sync::RwLock;
use tracing::{debug, warn};
use zayden_app::applications::{AppKind, Slot};
use zayden_app::entitlement::Tier;
use zayden_app::tasks::{NewTask, ScheduledTasks};
use zayden_core::{Identity, RuntimeState, Scope, TaskCtx, as_i64, feature_tier};

use crate::announce::ANNOUNCE;
use crate::error::{LeaderboardError, Result};
use crate::names::Names;
use crate::podium::{self, Podium};
use crate::posts::{self, MessageRef, Publisher};

/// Settles one guild's rules and refreshes its live boards.
pub const GUILD: &str = "leaderboard_guild";
/// Runs the payouts that every server shares.
pub const CLOSE: &str = "leaderboard_close";
pub const TAKE_DOWN: &str = "leaderboard_take_down";
pub const KINDS: &[&str] = &[GUILD, CLOSE, ANNOUNCE, TAKE_DOWN];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuildPayload {
    pub guild: i64,
}

fn encode(payload: &(impl Serialize + Sync)) -> sqlx::Result<serde_json::Value> {
    serde_json::to_value(payload).map_err(|e| sqlx::Error::Encode(Box::new(e)))
}

fn guild_task(guild: i64, run_at: Timestamp) -> sqlx::Result<NewTask> {
    Ok(NewTask {
        kind: GUILD,
        key: format!("leaderboard:guild:{guild}"),
        run_at,
        payload: encode(&GuildPayload { guild })?,
    })
}

/// Runs a guild's rules soon instead of on the next tick.
pub async fn queue_guild(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
) -> sqlx::Result<()> {
    let task = guild_task(guild, Timestamp::now())?;
    ScheduledTasks::upsert_for_guild(conn, guild, slot, &task).await?;
    Ok(())
}

pub(crate) async fn queue_removal(
    conn: &mut PgConnection,
    slot: Slot,
    message: MessageRef,
) -> sqlx::Result<()> {
    let task = NewTask {
        kind: TAKE_DOWN,
        key: format!("leaderboard:take_down:{}", message.message),
        run_at: Timestamp::now(),
        payload: encode(&message)?,
    };
    ScheduledTasks::upsert_for_guild(conn, message.guild, slot, &task).await?;
    Ok(())
}

/// Only queues: the bot's cron loop runs one job at a time.
pub async fn tick(pool: &PgPool, me: Identity, now: Timestamp) -> sqlx::Result<()> {
    let application = me.application_i64();
    let guilds = sqlx::query_scalar!(
        r#"SELECT w.guild_id AS "guild_id!" FROM (
               SELECT guild_id FROM podium_rules WHERE slot = $1
               UNION
               SELECT guild_id FROM board_posts WHERE slot = $1 AND kind = 'live'
           ) w
           WHERE serving_application(w.guild_id, $1) = $2"#,
        me.slot.as_str(),
        application
    )
    .fetch_all(pool)
    .await?;

    let mut tasks = guilds
        .into_iter()
        .map(|guild| guild_task(guild, now))
        .collect::<sqlx::Result<Vec<_>>>()?;
    if me.kind == AppKind::Default {
        tasks.push(NewTask {
            kind: CLOSE,
            key: "leaderboard:close".to_owned(),
            run_at: now,
            payload: serde_json::Value::Null,
        });
    }
    ScheduledTasks::ensure(pool, application, &tasks).await
}

/// The first board with this key.
pub(crate) fn board_in(
    providers: &[(&'static str, Arc<dyn BoardProvider>)],
    key: &str,
) -> Option<(Arc<dyn BoardProvider>, &'static BoardDef)> {
    providers.iter().find_map(|(_, provider)| {
        let board = provider.boards().iter().find(|board| board.key == key)?;
        Some((Arc::clone(provider), board))
    })
}

async fn is_unlocked(cx: &TaskCtx<'_>, guild: GuildId, board: &BoardDef) -> bool {
    let Some(feature) = podium::paid_feature(board) else {
        return true;
    };
    let (http, me) = (&cx.ctx.http, cx.me.user_id);
    let tier =
        feature_tier(http, &cx.app.entitlements, feature, me, Some(guild)).await;
    tier >= Tier::Pro
}

/// A board whose module is off is skipped: role holders and posts stay as they are.
/// A failure waits for the next tick and does not hold up the rest.
pub(crate) async fn run_guild(
    cx: &TaskCtx<'_>,
    names: &Names,
    guild: GuildId,
) -> Result<()> {
    let (pool, slot, now) = (&cx.app.db, cx.me.slot, Timestamp::now());
    let scope = Scope::new(Some(guild), slot);
    let boards = cx.caps.all::<dyn BoardProvider>(scope).await;
    let emojis = cx.ctx.data::<RwLock<RuntimeState>>().read().await.emojis();
    let guild_id = as_i64(guild.get());

    let rewards = RewardRules::load(pool, guild_id).await?;
    let podium = Podium { pool, guild, slot, emojis: &emojis, rewards, now };
    for rule in podium::list(pool, guild_id, slot).await? {
        let Some((provider, board)) = board_in(&boards, &rule.board) else {
            continue;
        };
        if !is_unlocked(cx, guild, board).await {
            continue;
        }
        if let Err(error) = podium.apply(&rule, &*provider, board).await {
            warn!(?error, %guild, rule = rule.id, "podium rule failed");
        }
    }

    let http = &cx.ctx.http;
    let publisher = Publisher { http, pool, names, emojis: &emojis, slot };
    for post in posts::live(pool, guild_id, slot).await? {
        let Some((provider, board)) = board_in(&boards, &post.board) else {
            continue;
        };
        match publisher.refresh(&post, &*provider, board).await {
            Ok(()) => {},
            Err(LeaderboardError::Discord(error))
                if posts::is_out_of_reach(&error) =>
            {
                debug!(?error, %guild, post = post.id, "live board out of reach");
            },
            Err(error) => {
                warn!(?error, %guild, post = post.id, "live board failed");
            },
        }
    }
    Ok(())
}
