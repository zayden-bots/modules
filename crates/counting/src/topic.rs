use std::fmt::Write as _;

use jiff::{SignedDuration, Timestamp};
use serenity::all::{ChannelId, EditChannel, GuildId};
use zayden_core::{TaskCtx, as_i64};

use crate::error::Result;
use crate::state::CountingState;
use crate::tasks::{ChannelPayload, TOPIC};
use crate::{screen, settings, store, sync, webhook};

pub const MAX_TOPIC: usize = 1024;

#[must_use]
pub fn topic_text(next: &str, best: i64, goal: Option<i64>, idx: i64) -> String {
    let mut text = format!("Next: {next} · Best: #{best}");
    if let Some(goal) = goal {
        let pct = i128::from(idx.max(0))
            .saturating_mul(100)
            .checked_div(i128::from(goal))
            .unwrap_or(0)
            .clamp(0, 100);
        let _ = write!(text, " · Goal: count #{goal} ({pct}%)");
    }
    if text.chars().count() > MAX_TOPIC {
        text = text.chars().take(MAX_TOPIC).collect();
    }
    text
}

pub const MIN_EDIT_SECS: i64 = 300;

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
    let result = edit_topic(state, cx, key, payload).await;
    sync::finish(cx, TOPIC, key, payload, result).await
}

async fn edit_topic(
    state: &CountingState,
    cx: &TaskCtx<'_>,
    key: &str,
    payload: ChannelPayload,
) -> Result<()> {
    let pool = &cx.app.db;
    let channel = as_i64(payload.channel_id);
    let Some(config) = settings::load(pool, channel).await? else {
        return Ok(());
    };
    if config.guild_id != as_i64(payload.guild_id) || !config.topic {
        return Ok(());
    }
    let Some(row) = store::channel(pool, channel).await? else {
        return Ok(());
    };
    let next = crate::engine::expected(&row.state, row.rules)
        .map_or_else(|| "-".to_owned(), |n| row.system.format(n));
    let text = topic_text(&next, row.state.best, config.goal, row.state.idx);
    if state.topic_last.get(&channel).await.as_deref() == Some(text.as_str()) {
        return Ok(());
    }
    if let Some(last) = state.topic_edited.get(&channel).await {
        let due = last.checked_add(SignedDuration::from_secs(MIN_EDIT_SECS));
        if let Ok(due) = due
            && due > Timestamp::now()
        {
            return sync::continue_later(cx, TOPIC, key, payload, due).await;
        }
    }
    let edited = EditChannel::new()
        .topic(text.clone())
        .execute(&cx.ctx.http, ChannelId::new(payload.channel_id))
        .await;
    match edited {
        Ok(_) => {
            state.topic_last.insert(channel, text).await;
            state.topic_edited.insert(channel, Timestamp::now()).await;
            Ok(())
        },
        Err(error) if sync::permanent(&error) => {
            tracing::debug!(status = ?webhook::status(&error), "counting topic edit skipped");
            Ok(())
        },
        Err(error) => Err(error.into()),
    }
}
