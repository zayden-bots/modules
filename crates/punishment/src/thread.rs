use std::sync::Arc;
use std::time::Duration;

use serenity::all::{
    AutoArchiveDuration,
    ChannelId,
    ChannelType,
    CreateAllowedMentions,
    CreateMessage,
    CreateThread,
    EditMessage,
    EditThread,
    MessageId,
    ThreadId,
    UserId,
};
use serenity::http::Http;
use sqlx::PgPool;
use zayden_core::{
    RetryBudget,
    as_i64,
    as_u64,
    edit_if_present,
    retry_transient,
    text,
};

use crate::error::{PunishmentError, Result};
use crate::{embeds, store};

const NAME_CHARS: usize = 100;
const RETRY: RetryBudget = RetryBudget::new(3, Duration::from_millis(500));

pub(crate) async fn create(
    http: &Http,
    channel: ChannelId,
    member_name: &str,
) -> Result<ThreadId> {
    let name = text::truncate(&format!("Lines · {member_name}"), NAME_CHARS, "…");
    let thread = channel
        .create_thread(
            http,
            CreateThread::new(name)
                .kind(ChannelType::PrivateThread)
                .invitable(false)
                .auto_archive_duration(AutoArchiveDuration::OneWeek),
        )
        .await
        .map_err(|error| {
            tracing::warn!(?error, %channel, "punishment thread create failed");
            PunishmentError::ThreadFailed(channel.get())
        })?;
    Ok(thread.id)
}

/// Posts the card and brings both people in.
pub(crate) async fn fill(
    http: &Http,
    pool: &PgPool,
    channel: ChannelId,
    thread: ThreadId,
    id: i64,
) -> Result<()> {
    let punishment =
        store::get(pool, id).await?.ok_or(PunishmentError::NothingActive)?;
    let user = UserId::new(as_u64(punishment.user_id));
    let issuer = UserId::new(as_u64(punishment.issuer_id));

    let card = thread
        .widen()
        .send_message(
            http,
            CreateMessage::new()
                .content(format!("<@{user}>, you've got some writing to do."))
                .allowed_mentions(CreateAllowedMentions::new().users(vec![user]))
                .embed(embeds::card(&punishment)),
        )
        .await
        .map_err(|error| {
            tracing::warn!(?error, %channel, "punishment card failed");
            PunishmentError::ThreadFailed(channel.get())
        })?;
    store::set_card(pool, id, as_i64(card.id.get())).await?;

    thread.add_thread_member(http, user).await.map_err(|error| {
        tracing::warn!(?error, %channel, "punishment member add failed");
        PunishmentError::MemberNotAdded(channel.get())
    })?;
    if let Err(error) = thread.add_thread_member(http, issuer).await {
        tracing::debug!(?error, "punishment issuer add failed");
    }
    Ok(())
}

pub(crate) async fn refresh_card(http: Arc<Http>, pool: PgPool, id: i64) {
    let punishment = match store::get(&pool, id).await {
        Ok(Some(punishment)) => punishment,
        Ok(None) => return,
        Err(error) => {
            tracing::warn!(?error, "punishment card load failed");
            return;
        },
    };
    let (Some(thread), Some(message)) =
        (punishment.thread_id, punishment.card_message_id)
    else {
        return;
    };
    let edited = edit_if_present(
        &http,
        ThreadId::new(as_u64(thread)).widen(),
        MessageId::new(as_u64(message)),
        EditMessage::new().embed(embeds::card(&punishment)),
    )
    .await;
    if let Err(error) = edited {
        tracing::debug!(?error, "punishment card edit failed");
    }
}

/// Says `content`, then locks the thread. `ping` is notified if given.
pub(crate) async fn close(
    http: &Http,
    thread: ThreadId,
    content: String,
    ping: Option<UserId>,
) {
    let mentions = CreateAllowedMentions::new().users(Vec::from_iter(ping));
    let message = CreateMessage::new().content(content).allowed_mentions(mentions);
    let sent = retry_transient(RETRY, || {
        thread.widen().send_message(http, message.clone())
    });
    if let Err(error) = sent.await {
        tracing::debug!(?error, "punishment sign-off failed");
    }
    let locked = retry_transient(RETRY, || {
        thread.edit(http, EditThread::new().archived(true).locked(true))
    });
    if let Err(error) = locked.await {
        tracing::warn!(?error, %thread, "punishment thread lock failed");
    }
}

pub(crate) async fn delete(http: &Http, thread: ThreadId) {
    if let Err(error) =
        thread.widen().delete(http, Some("Punishment could not start")).await
    {
        tracing::debug!(?error, "punishment thread delete failed");
    }
}
