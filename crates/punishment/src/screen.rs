use std::sync::Arc;
use std::time::Instant;

use serenity::all::{
    GenericChannelId,
    GuildId,
    Message,
    MessageId,
    ReactionType,
    TypingStartEvent,
};
use serenity::http::Http;
use serenity::small_fixed_array::FixedString;
use zayden_core::{EventCtx, Screen, as_i64};

use crate::embeds::{TOO_FAST, WRONG_NUMBER, WRONG_TEXT};
use crate::error::Result;
use crate::lines::Verdict;
use crate::state::PunishmentState;
use crate::store::{self, Attempt};
use crate::typing::looks_pasted;
use crate::{report, thread};

const CARD_EVERY: i32 = 5;

pub(crate) async fn screen(
    state: &PunishmentState,
    cx: &EventCtx<'_>,
    msg: &Message,
) -> Result<Screen> {
    let arrived = Instant::now();
    let Some(guild_id) = msg.guild_id else {
        return Ok(Screen::Pass);
    };
    let (thread_id, user_id) =
        (as_i64(msg.channel_id.get()), as_i64(msg.author.id.get()));
    if !is_writing(state, cx, guild_id, thread_id, user_id).await?
        || !module_on(cx, guild_id).await
    {
        return Ok(Screen::Pass);
    }

    let typed_for = state.typing.take(thread_id, user_id, arrived);
    let recorded = store::record(&cx.app.db, &Attempt {
        thread_id,
        user_id,
        message_id: as_i64(msg.id.get()),
        text: &msg.content,
        pasted: looks_pasted(&msg.content, typed_for),
    })
    .await?;
    let Some(recorded) = recorded else {
        return Ok(Screen::Pass);
    };

    if recorded.is_finished() {
        state.forget(as_i64(guild_id.get()), cx.me.slot).await;
    }

    let http = Arc::clone(&cx.ctx.http);
    let pool = cx.app.db.clone();
    let (channel, message, me) = (msg.channel_id, msg.id, cx.me);
    tokio::spawn(async move {
        let emoji = match recorded.verdict {
            Verdict::Counted => {
                if recorded.done % CARD_EVERY == 0 || recorded.is_finished() {
                    thread::refresh_card(
                        Arc::clone(&http),
                        pool.clone(),
                        recorded.id,
                    )
                    .await;
                }
                if recorded.is_finished() {
                    report::deliver_one(&http, &pool, me, recorded.id).await;
                }
                return;
            },
            Verdict::Chat => return,
            Verdict::WrongNumber => WRONG_NUMBER,
            Verdict::WrongText => WRONG_TEXT,
            Verdict::TooFast => TOO_FAST,
        };
        react(&http, channel, message, emoji).await;
    });

    Ok(Screen::Consumed)
}

pub(crate) async fn typing(
    state: &PunishmentState,
    cx: &EventCtx<'_>,
    event: &TypingStartEvent,
) -> Result<()> {
    let arrived = Instant::now();
    let Some(guild_id) = event.guild_id else {
        return Ok(());
    };
    let (thread_id, user_id) =
        (as_i64(event.channel_id.get()), as_i64(event.user_id.get()));
    if is_writing(state, cx, guild_id, thread_id, user_id).await? {
        state.typing.start(thread_id, user_id, arrived);
    }
    Ok(())
}

async fn is_writing(
    state: &PunishmentState,
    cx: &EventCtx<'_>,
    guild_id: GuildId,
    thread_id: i64,
    user_id: i64,
) -> Result<bool> {
    let active =
        state.active(&cx.app.db, as_i64(guild_id.get()), cx.me.slot).await?;
    Ok(active.get(&thread_id) == Some(&user_id))
}

async fn module_on(cx: &EventCtx<'_>, guild_id: GuildId) -> bool {
    match cx.app.modules.states(as_i64(guild_id.get()), cx.me.slot).await {
        Ok(states) => states.get("punishment") != Some(&false),
        Err(error) => {
            tracing::warn!(?error, %guild_id, "failed to read module state");
            true
        },
    }
}

async fn react(
    http: &Http,
    channel: GenericChannelId,
    message: MessageId,
    emoji: &'static str,
) {
    let reaction = ReactionType::Unicode(FixedString::from_static_trunc(emoji));
    if let Err(error) = channel.create_reaction(http, message, reaction).await {
        tracing::debug!(?error, "punishment reaction failed");
    }
}
