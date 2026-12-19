use serenity::all::{
    CreateAllowedMentions,
    CreateMessage,
    GenericChannelId,
    GuildId,
    Message,
    MessageId,
};
use zayden_core::{EventCtx, as_i64};

use crate::attempt::{self, Attempt};
use crate::error::Result;
use crate::screen::counting_enabled;
use crate::state::CountingState;
use crate::store::{self, LastCount};
use crate::system::NumberSystem;

async fn last_for(
    state: &CountingState,
    cx: &EventCtx<'_>,
    channel_id: GenericChannelId,
    message_id: MessageId,
) -> Result<Option<(LastCount, NumberSystem, bool, bool)>> {
    let channel = as_i64(channel_id.get());
    let Some(config) = state.config.get(&cx.app.db, channel).await? else {
        return Ok(None);
    };
    let last = store::last_count(&cx.app.db, channel)
        .await?
        .filter(|last| last.message_id == as_i64(message_id.get()));
    Ok(last.map(|last| (last, config.system, config.talking, config.math)))
}

async fn announce(
    cx: &EventCtx<'_>,
    channel_id: GenericChannelId,
    content: String,
) -> Result<()> {
    channel_id
        .send_message(
            &cx.ctx.http,
            CreateMessage::new()
                .content(content)
                .allowed_mentions(CreateAllowedMentions::new()),
        )
        .await?;
    Ok(())
}

pub(crate) async fn on_delete(
    state: &CountingState,
    cx: &EventCtx<'_>,
    channel_id: GenericChannelId,
    message_id: MessageId,
    guild_id: Option<GuildId>,
) -> Result<()> {
    let Some(guild_id) = guild_id else {
        return Ok(());
    };
    if !counting_enabled(cx, guild_id).await {
        return Ok(());
    }
    let Some((last, ..)) = last_for(state, cx, channel_id, message_id).await? else {
        return Ok(());
    };
    announce(
        cx,
        channel_id,
        format!(
            "⚠️ <@{}> deleted their count of **{}**. The next number is **{}**.",
            last.user_id,
            last.system.format(last.value),
            last.system.format(last.next)
        ),
    )
    .await
}

pub(crate) async fn on_update(
    state: &CountingState,
    cx: &EventCtx<'_>,
    msg: &Message,
) -> Result<()> {
    let Some(guild_id) = msg.guild_id else {
        return Ok(());
    };
    if msg.author.bot() || msg.edited_timestamp.is_none() {
        return Ok(());
    }
    if !counting_enabled(cx, guild_id).await {
        return Ok(());
    }
    let Some((last, system, talking, math)) =
        last_for(state, cx, msg.channel_id, msg.id).await?
    else {
        return Ok(());
    };
    let unchanged = match attempt::classify(&msg.content, system, talking, math) {
        Attempt::Value(e) => e.value == last.value,
        Attempt::Either { literal, factorial } => {
            literal == last.value || factorial.value == last.value
        },
        Attempt::Guess(value) => value == last.value,
        Attempt::Ignore | Attempt::Error(_) => false,
    };
    if unchanged {
        return Ok(());
    }
    if !state.edit_reposts.entry(msg.id.get()).or_insert(()).is_fresh() {
        return Ok(());
    }
    announce(
        cx,
        msg.channel_id,
        format!(
            "✏️ <@{}> edited their count of **{}**. The next number is **{}**.",
            last.user_id,
            last.system.format(last.value),
            last.system.format(last.next)
        ),
    )
    .await
}
