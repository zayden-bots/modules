use std::collections::HashSet;

use jiff::SignedDuration;
use serenity::all::{
    ChannelId,
    Colour,
    CreateAllowedMentions,
    CreateEmbed,
    CreateEmbedFooter,
    CreateMessage,
    EditMessage,
    GuildId,
    Http,
    MessageId,
    RoleId,
    Timestamp,
    UserId,
};
use sqlx::PgPool;
use zayden_app::entitlement::{Feature, Tier};
use zayden_core::{TaskCtx, after_now, as_i64, as_u64, feature_tier};

use crate::automation_store::{self, Liveboard};
use crate::error::{CountingError, Result};
use crate::leaderboard::{self, Board, Period, Row, Scope};
use crate::state::CountingState;
use crate::store::{self, ChannelRow};
use crate::tasks::{
    self,
    ChannelPayload,
    SYNC,
    base_key,
    continuation_key,
    continuation_number,
};
use crate::{screen, settings, webhook};

pub const MAX_ROLE_OPS: usize = 20;
const MAX_CONTINUATIONS: u32 = 10;
const CONTINUATION_SECS: i64 = 60;
const BOARD_ROWS: usize = 10;
const POSITION_USERS: usize = 25;
const REASON: &str = "Counting position role";

#[must_use]
pub fn role_diff(current: &[i64], desired: &[i64]) -> (Vec<i64>, Vec<i64>) {
    let wanted: HashSet<i64> = desired.iter().copied().collect();
    let held: HashSet<i64> = current.iter().copied().collect();
    let remove = current.iter().copied().filter(|id| !wanted.contains(id)).collect();
    let add = desired.iter().copied().filter(|id| !held.contains(id)).collect();
    (remove, add)
}

pub(crate) fn permanent(error: &serenity::Error) -> bool {
    matches!(webhook::status(error), Some(403 | 404))
}

pub(crate) async fn finish(
    cx: &TaskCtx<'_>,
    kind: &'static str,
    key: &str,
    payload: ChannelPayload,
    result: Result<()>,
) -> Result<()> {
    let Err(error) = result else {
        return Ok(());
    };
    if let CountingError::Discord(discord) = &error
        && permanent(discord)
    {
        tracing::debug!(?error, kind, "counting task hit a permanent Discord error");
        return Ok(());
    }
    let retried =
        tasks::retry(&cx.app.db, cx.me.application_i64(), kind, key, payload).await;
    match retried {
        Ok(true) => tracing::debug!(?error, kind, "counting task will retry"),
        Ok(false) => tracing::warn!(?error, kind, "counting task gave up"),
        Err(retry_error) => {
            tracing::warn!(?error, ?retry_error, kind, "counting task retry failed");
        },
    }
    Ok(())
}

pub(crate) async fn continue_later(
    cx: &TaskCtx<'_>,
    kind: &'static str,
    key: &str,
    payload: ChannelPayload,
    run_at: jiff::Timestamp,
) -> Result<()> {
    let next = continuation_number(key).saturating_add(1);
    if next > MAX_CONTINUATIONS {
        return Ok(());
    }
    tasks::enqueue(
        &cx.app.db,
        cx.me.application_i64(),
        kind,
        continuation_key(base_key(key), next),
        ChannelPayload { attempt: 0, ..payload },
        run_at,
    )
    .await
}

pub(crate) async fn run(
    state: &CountingState,
    cx: &TaskCtx<'_>,
    key: &str,
    payload: ChannelPayload,
) -> Result<()> {
    if !screen::module_on(
        &cx.app,
        cx.me,
        GuildId::new(payload.guild_id),
        "counting",
        true,
    )
    .await
    {
        return Ok(());
    }
    let lock = state.channel_lock(as_i64(payload.channel_id));
    let _guard = lock.lock().await;
    let result = sync_channel(state, cx, key, payload).await;
    finish(cx, SYNC, key, payload, result).await
}

async fn sync_channel(
    state: &CountingState,
    cx: &TaskCtx<'_>,
    key: &str,
    payload: ChannelPayload,
) -> Result<()> {
    let pool = &cx.app.db;
    let channel = as_i64(payload.channel_id);
    let guild = as_i64(payload.guild_id);
    let Some(config) = settings::load(pool, channel).await? else {
        return Ok(());
    };
    if config.guild_id != guild {
        return Ok(());
    }
    let http = &cx.ctx.http;
    let tier = feature_tier(
        http,
        &cx.app.entitlements,
        Feature::Counting,
        cx.me.user_id,
        Some(GuildId::new(payload.guild_id)),
    )
    .await;
    if tier < Tier::Pro {
        return Ok(());
    }
    let automation = state.automation.get(pool, channel).await?;
    let board = if automation.liveboard {
        refresh_liveboard(http, pool, guild, channel).await
    } else {
        Ok(())
    };
    let roles = if automation.position_roles {
        sync_position_roles(cx, key, payload).await
    } else {
        Ok(())
    };
    board.and(roles)
}

async fn top_users(
    pool: &PgPool,
    guild: i64,
    channel: i64,
    limit: usize,
) -> Result<Vec<Row>> {
    let scope = Scope { guild_id: guild, channel_id: Some(channel) };
    let mut rows = Vec::new();
    for page_no in 1..=3 {
        let page =
            leaderboard::page(pool, Board::Users, scope, Period::All, page_no)
                .await?;
        rows.extend(page.rows);
        if !page.has_next || rows.len() >= limit {
            break;
        }
    }
    rows.truncate(limit);
    Ok(rows)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Published {
    Done,
    Forbidden,
}

fn next_text(row: &ChannelRow) -> String {
    crate::engine::expected(&row.state, row.rules)
        .map_or_else(|| "-".to_owned(), |n| row.system.format(n))
}

fn board_embed(name: &str, row: &ChannelRow, top: &[Row]) -> CreateEmbed<'static> {
    let lines = top
        .iter()
        .zip(1_u64..)
        .map(|(entry, place)| leaderboard::line(Board::Users, place, entry))
        .collect::<Vec<_>>()
        .join("\n");
    let description =
        if lines.is_empty() { "No counts yet.".to_owned() } else { lines };
    CreateEmbed::new()
        .title(format!("Counting in #{name}"))
        .description(description)
        .field("Current", row.system.format(row.state.current), true)
        .field("Next", next_text(row), true)
        .field("Best", format!("#{}", row.state.best), true)
        .field("Fails", row.state.fails.to_string(), true)
        .footer(CreateEmbedFooter::new("Updated"))
        .timestamp(Timestamp::now())
        .colour(Colour::TEAL)
}

async fn channel_name(http: &Http, channel: i64) -> String {
    let id = ChannelId::new(as_u64(channel));
    let name = http
        .get_channel(id.widen())
        .await
        .ok()
        .and_then(serenity::all::Channel::guild)
        .map(|found| found.base.name.to_string());
    name.unwrap_or_else(|| channel.to_string())
}

async fn post(
    http: &Http,
    pool: &PgPool,
    channel: i64,
    target: i64,
    embed: CreateEmbed<'static>,
) -> Result<Published> {
    let builder = CreateMessage::new()
        .embed(embed)
        .allowed_mentions(CreateAllowedMentions::new());
    match ChannelId::new(as_u64(target)).widen().send_message(http, builder).await {
        Ok(message) => {
            automation_store::set_liveboard_message(
                pool,
                channel,
                target,
                as_i64(message.id.get()),
            )
            .await?;
            Ok(Published::Done)
        },
        Err(error) if webhook::status(&error) == Some(403) => {
            tracing::debug!("counting liveboard post forbidden");
            Ok(Published::Forbidden)
        },
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn publish_liveboard(
    http: &Http,
    pool: &PgPool,
    guild: i64,
    channel: i64,
    board: Liveboard,
) -> Result<Published> {
    let Some(row) = store::channel(pool, channel)
        .await?
        .filter(|row| row.enabled && row.guild_id == guild)
    else {
        return Ok(Published::Done);
    };
    let top = top_users(pool, guild, channel, BOARD_ROWS).await?;
    let name = channel_name(http, channel).await;
    let embed = board_embed(&name, &row, &top);
    let target = board.target_channel_id;
    let Some(message_id) = board.message_id else {
        return post(http, pool, channel, target, embed).await;
    };
    let builder = EditMessage::new()
        .embed(embed.clone())
        .allowed_mentions(CreateAllowedMentions::new());
    let edited = ChannelId::new(as_u64(target))
        .widen()
        .edit_message(http, MessageId::new(as_u64(message_id)), builder)
        .await;
    match edited {
        Ok(_) => {
            automation_store::set_liveboard_message(
                pool, channel, target, message_id,
            )
            .await?;
            Ok(Published::Done)
        },
        Err(error) if webhook::status(&error) == Some(404) => {
            post(http, pool, channel, target, embed).await
        },
        Err(error) if webhook::status(&error) == Some(403) => {
            tracing::debug!("counting liveboard edit forbidden");
            Ok(Published::Forbidden)
        },
        Err(error) => Err(error.into()),
    }
}

async fn refresh_liveboard(
    http: &Http,
    pool: &PgPool,
    guild: i64,
    channel: i64,
) -> Result<()> {
    if let Some(board) = automation_store::liveboard(pool, channel).await? {
        publish_liveboard(http, pool, guild, channel, board).await?;
    }
    Ok(())
}

struct Budget(usize);

impl Budget {
    const fn take(&mut self) -> bool {
        if self.0 == 0 {
            return false;
        }
        self.0 -= 1;
        true
    }
}

async fn sync_position_roles(
    cx: &TaskCtx<'_>,
    key: &str,
    payload: ChannelPayload,
) -> Result<()> {
    let pool = &cx.app.db;
    let http = &cx.ctx.http;
    let channel = as_i64(payload.channel_id);
    let guild = as_i64(payload.guild_id);
    let roles = automation_store::list_position_roles(pool, guild, channel).await?;
    if roles.is_empty() {
        return Ok(());
    }
    let top: Vec<i64> = top_users(pool, guild, channel, POSITION_USERS)
        .await?
        .into_iter()
        .map(|row| row.id)
        .collect();
    let guild_id = GuildId::new(payload.guild_id);
    let mut budget = Budget(MAX_ROLE_OPS);
    let mut capped = false;
    let mut failure: Option<CountingError> = None;

    for role in roles {
        let take = usize::try_from(role.top_n).unwrap_or(0).min(top.len());
        let desired = top.get(..take).unwrap_or(&[]);
        let current = crate::holders::holders(pool, channel, role.role_id).await?;
        let (remove, add) = role_diff(&current, desired);
        let role_id = RoleId::new(as_u64(role.role_id));
        let mut gone: HashSet<i64> = HashSet::new();
        let mut added: Vec<i64> = Vec::new();

        for user in remove {
            if !budget.take() {
                capped = true;
                break;
            }
            let result = http
                .remove_member_role(
                    guild_id,
                    UserId::new(as_u64(user)),
                    role_id,
                    Some(REASON),
                )
                .await;
            match result {
                Ok(()) => {
                    gone.insert(user);
                },
                Err(error) if permanent(&error) => {
                    tracing::debug!(status = ?webhook::status(&error), "counting position role remove skipped");
                    gone.insert(user);
                },
                Err(error) => failure = failure.or(Some(error.into())),
            }
        }
        for user in add {
            if !budget.take() {
                capped = true;
                break;
            }
            let result = http
                .add_member_role(
                    guild_id,
                    UserId::new(as_u64(user)),
                    role_id,
                    Some(REASON),
                )
                .await;
            match result {
                Ok(()) => added.push(user),
                Err(error) if permanent(&error) => {
                    tracing::debug!(status = ?webhook::status(&error), "counting position role add skipped");
                },
                Err(error) => failure = failure.or(Some(error.into())),
            }
        }

        if !gone.is_empty() || !added.is_empty() {
            let mut next: Vec<i64> =
                current.iter().copied().filter(|id| !gone.contains(id)).collect();
            next.extend(added);
            crate::holders::replace_holders(pool, channel, role.role_id, &next)
                .await?;
        }
        if capped {
            break;
        }
    }

    if capped {
        tracing::debug!("counting position role sync hit the op cap");
        continue_later(
            cx,
            SYNC,
            key,
            payload,
            after_now(SignedDuration::from_secs(CONTINUATION_SECS)),
        )
        .await?;
    }
    failure.map_or(Ok(()), Err)
}
