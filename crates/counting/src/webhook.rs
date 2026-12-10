use std::sync::Arc;

use moka::sync::Cache;
use serenity::all::{
    ChannelId,
    CreateAllowedMentions,
    CreateAttachment,
    CreateWebhook,
    ExecuteWebhook,
    GenericChannelId,
    Http,
    Message,
    MessageId,
    WebhookId,
};
use serenity::secrets::SecretString;
use sqlx::PgPool;
use tokio::sync::mpsc::{self, Sender};
use zayden_core::{as_i64, as_u64};

use crate::error::CountingError;
use crate::screen::{react, render_echo, reply_png};
use crate::settings::{self, WebhookCreds};
use crate::state::CountingState;
use crate::store;

const NAME_CHARS: usize = 80;
const MAX_TOKEN_LEN: usize = 256;
const FALLBACK_NAME: &str = "Zayden Counting";
const QUEUE_DEPTH: usize = 16;

pub(crate) struct RepostJob {
    pub(crate) channel_id: GenericChannelId,
    pub(crate) message_id: MessageId,
    pub(crate) username: String,
    pub(crate) avatar_url: String,
    pub(crate) text: String,
    pub(crate) new_record: bool,
    pub(crate) latex: Option<String>,
}

impl RepostJob {
    pub(crate) fn new(
        message: &Message,
        text: String,
        new_record: bool,
        latex: Option<String>,
    ) -> Self {
        let name = message
            .member
            .as_ref()
            .and_then(|member| member.nick.as_deref())
            .unwrap_or_else(|| message.author.display_name());
        let username = webhook_username(name);
        Self {
            channel_id: message.channel_id,
            message_id: message.id,
            username,
            avatar_url: message.author.face(),
            text,
            new_record,
            latex,
        }
    }
}

fn webhook_username(name: &str) -> String {
    let name: String = name.trim().chars().take(NAME_CHARS).collect();
    let lower = name.to_lowercase();
    if name.is_empty()
        || lower.contains("discord")
        || lower.contains("clyde")
        || lower == "everyone"
        || lower == "here"
    {
        FALLBACK_NAME.to_owned()
    } else {
        name
    }
}

enum Repost {
    Done(MessageId),
    Fallback,
}

pub(crate) fn status(error: &serenity::Error) -> Option<u16> {
    if let serenity::Error::Http(http) = error {
        http.status_code().map(|code| code.as_u16())
    } else {
        None
    }
}

fn db_code(error: &CountingError) -> Option<String> {
    if let CountingError::Database(error) = error {
        error
            .as_database_error()
            .and_then(sqlx::error::DatabaseError::code)
            .map(std::borrow::Cow::into_owned)
    } else {
        None
    }
}

pub(crate) async fn create(
    http: &Http,
    channel_id: ChannelId,
) -> Result<(WebhookId, SecretString), serenity::Error> {
    let webhook = channel_id
        .create_webhook(
            http,
            CreateWebhook::new(FALLBACK_NAME)
                .audit_log_reason("Counting webhook reposts"),
        )
        .await?;
    match webhook.token {
        Some(token)
            if (1..=MAX_TOKEN_LEN).contains(&token.expose_secret().len()) =>
        {
            Ok((webhook.id, token))
        },
        Some(_) | None => {
            if let Err(error) = http.delete_webhook(webhook.id, None).await {
                tracing::debug!(status = ?status(&error), "counting webhook cleanup failed");
            }
            Err(serenity::Error::Model(serenity::model::ModelError::NoTokenSet))
        },
    }
}

pub(crate) fn enqueue(
    state: &CountingState,
    http: &Arc<Http>,
    pool: &PgPool,
    job: RepostJob,
) -> bool {
    let channel = as_i64(job.channel_id.get());
    if state.webhook_backoff.contains_key(&channel) {
        return false;
    }
    let sender = state.reposters.get_with(channel, || {
        spawn_worker(Arc::clone(http), pool.clone(), state.webhook_backoff.clone())
    });
    match sender.try_send(job) {
        Ok(()) => true,
        Err(mpsc::error::TrySendError::Closed(_)) => {
            state.reposters.invalidate(&channel);
            false
        },
        Err(mpsc::error::TrySendError::Full(_)) => false,
    }
}

fn spawn_worker(
    http: Arc<Http>,
    pool: PgPool,
    backoff: Cache<i64, ()>,
) -> Sender<RepostJob> {
    let (tx, mut rx) = mpsc::channel::<RepostJob>(QUEUE_DEPTH);
    tokio::spawn(async move {
        while let Some(job) = rx.recv().await {
            let png = match job.latex.as_deref() {
                Some(latex) => render_echo(latex).await,
                None => None,
            };
            match repost(&http, &pool, &backoff, &job, png.clone()).await {
                Repost::Done(posted) => {
                    if job.new_record {
                        react(&http, job.channel_id, posted, "🎉").await;
                    }
                },
                Repost::Fallback => {
                    react(&http, job.channel_id, job.message_id, "✅").await;
                    if job.new_record {
                        react(&http, job.channel_id, job.message_id, "🎉").await;
                    }
                    if let Some(png) = png {
                        reply_png(&http, job.channel_id, job.message_id, png).await;
                    }
                },
            }
        }
    });
    tx
}

async fn discard(
    http: &Http,
    webhook_id: WebhookId,
    creds: &WebhookCreds,
    message_id: MessageId,
) {
    if let Err(error) = http
        .delete_webhook_message(
            webhook_id,
            None,
            creds.token.expose_secret(),
            message_id,
        )
        .await
    {
        tracing::debug!(status = ?status(&error), "counting webhook cleanup failed");
    }
}

async fn repost(
    http: &Http,
    pool: &PgPool,
    backoff: &Cache<i64, ()>,
    job: &RepostJob,
    png: Option<Vec<u8>>,
) -> Repost {
    let channel = as_i64(job.channel_id.get());
    let creds = match settings::webhook_creds(pool, channel).await {
        Ok(Some(creds)) => creds,
        Ok(None) => return Repost::Fallback,
        Err(error) => {
            tracing::warn!(code = ?db_code(&error), "counting webhook lookup failed");
            return Repost::Fallback;
        },
    };
    let webhook_id = WebhookId::new(as_u64(creds.id));

    let mut builder = ExecuteWebhook::new()
        .content(job.text.as_str())
        .username(job.username.as_str())
        .avatar_url(job.avatar_url.as_str())
        .allowed_mentions(CreateAllowedMentions::new());
    if let Some(png) = png {
        builder = builder.add_file(CreateAttachment::bytes(png, "count.png"));
    }
    let sent =
        builder.execute(http, webhook_id, creds.token.expose_secret(), true).await;
    let posted = match sent {
        Ok(Some(posted)) => posted,
        Ok(None) => return Repost::Fallback,
        Err(error) => {
            let code = status(&error);
            tracing::debug!(status = ?code, "counting webhook send failed");
            if matches!(code, Some(401 | 404))
                && let Err(error) =
                    settings::drop_broken_webhook(pool, channel, creds.id).await
            {
                tracing::warn!(code = ?db_code(&error), "counting webhook drop failed");
            }
            return Repost::Fallback;
        },
    };

    let original = as_i64(job.message_id.get());
    let reposted = as_i64(posted.id.get());
    if let Err(error) =
        store::set_last_message(pool, channel, original, reposted).await
    {
        tracing::warn!(code = ?db_code(&error), "counting last message swap failed");
        discard(http, webhook_id, &creds, posted.id).await;
        return Repost::Fallback;
    }

    match http.delete_message(job.channel_id, job.message_id).await {
        Ok(()) => Repost::Done(posted.id),
        Err(error) if status(&error) == Some(404) => Repost::Done(posted.id),
        Err(error) => {
            tracing::debug!(status = ?status(&error), "counting original delete failed");
            if let Err(error) =
                store::set_last_message(pool, channel, reposted, original).await
            {
                tracing::warn!(
                    code = ?db_code(&error),
                    "counting last message restore failed"
                );
            }
            discard(http, webhook_id, &creds, posted.id).await;
            backoff.insert(channel, ());
            Repost::Fallback
        },
    }
}
