use serenity::all::{
    Attachment,
    AutoArchiveDuration,
    ChannelId,
    CreateAttachment,
    CreateForumPost,
    CreateMessage,
    EditInteractionResponse,
    ThreadId,
};
use sha2::{Digest, Sha256};
use tracing::{error, warn};
use zayden_app::config::MarketSettingsRow;
use zayden_core::mod_log::Entry;
use zayden_core::{HandlerError, ModalCtx, as_i64, as_u64, is_transient};

use crate::access::{self, Caller};
use crate::error::Refusal;
use crate::fields::{Kind, Terms};
use crate::history::{self, line};
use crate::log::{self, MarketEntry};
use crate::media::Print;
use crate::reply::{Reply, fix_button};
use crate::state::MarketState;
use crate::store::{self, Begun, Listing, Submit};
use crate::{forum, render, tags};

#[derive(Default)]
pub(crate) struct Extras<'a> {
    pub(crate) terms: Option<Terms>,
    pub(crate) video: Option<&'a Attachment>,
    pub(crate) others: Vec<&'a Attachment>,
    pub(crate) link: Option<String>,
}

enum Outcome {
    Live(ThreadId),
    Closed,
    Failed(HandlerError),
    Unclear(HandlerError),
}

pub(crate) async fn publish(
    cx: &ModalCtx<'_>,
    state: &MarketState,
    kind: Kind,
    extras: Extras<'_>,
) -> Result<(), HandlerError> {
    let interaction = cx.interaction;
    let caller = Caller::new(interaction.guild_id, interaction.member(), cx.me)?;
    let settings = access::check(&cx.app, caller).await?;

    interaction.defer_ephemeral(&cx.ctx.http).await?;
    let let_in = access::let_in(&cx.ctx.http, &cx.app.db, caller, &settings).await;
    let mut reply =
        run(cx, state, caller, &settings, kind, extras).await.unwrap_or_else(|e| {
            error!(error = ?e, "market post failed");
            Reply::new(
                "Something went wrong, and there is no post. I kept your form, so you can try again.",
            )
            .button(fix_button(kind, "Open the form"))
        });
    if !let_in {
        reply.content.push_str(access::NOT_LET_IN);
    }
    interaction
        .edit_response(
            &cx.ctx.http,
            EditInteractionResponse::new()
                .content(reply.content)
                .components(crate::reply::rows(reply.buttons)),
        )
        .await?;
    Ok(())
}

async fn run(
    cx: &ModalCtx<'_>,
    state: &MarketState,
    caller: Caller<'_>,
    settings: &MarketSettingsRow,
    kind: Kind,
    extras: Extras<'_>,
) -> Result<Reply, HandlerError> {
    let submit = Submit {
        owner: caller.id(),
        application: cx.me.application_i64(),
        kind,
        terms: extras.terms,
        daily_posts: settings.daily_posts,
    };
    let mut tx = cx.app.db.begin().await?;
    let listing = match store::begin(&mut tx, &submit).await? {
        Begun::Posting(listing) => listing,
        Begun::NoDraft => return Ok(Reply::new(Refusal::NoDraft.to_string())),
        Begun::Restricted => return Ok(Reply::new(Refusal::Blocked.to_string())),
        Begun::DailyLimit => {
            let refusal = Refusal::DailyLimit(settings.daily_posts.into());
            return Ok(Reply::new(refusal.to_string()));
        },
        Begun::Invalid(problem) => {
            return Ok(
                Reply::new(problem.to_string()).button(fix_button(kind, "Fix"))
            );
        },
    };
    tx.commit().await?;

    match create(cx, settings, caller, &listing, extras).await {
        Outcome::Live(thread) => {
            state.forget(listing.guild, listing.slot).await;
            Ok(Reply::new(format!(
                "Your post is up: <#{thread}>\nThe buttons under it let you edit it, add tags and close it. It closes after 30 days without a message or an edit from you. I ask you first."
            )))
        },
        Outcome::Closed => Ok(Reply::new(
            "Your post was closed before it was up. Ask a moderator if you don't know why.",
        )),
        Outcome::Failed(error) => {
            let mut tx = cx.app.db.begin().await?;
            store::abandon(&mut tx, listing.id).await?;
            tx.commit().await?;
            Err(error)
        },
        Outcome::Unclear(error) => {
            error!(?error, listing = listing.id, "market post may have failed");
            Ok(Reply::new(
                "Discord didn't tell me whether your post is up. If you see it, leave it alone: I remove it. In about 15 minutes you get your form back, so press the same button on the panel then.",
            ))
        },
    }
}

async fn download(
    http: &reqwest::Client,
    file: &Attachment,
) -> Result<(CreateAttachment<'static>, Print), HandlerError> {
    let mut response = http
        .get(file.url.as_str())
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(HandlerError::new)?;
    let mut bytes = Vec::new();
    let mut hash = Sha256::new();
    while let Some(chunk) = response.chunk().await.map_err(HandlerError::new)? {
        hash.update(&chunk);
        bytes.extend_from_slice(&chunk);
    }
    let print = Print::of_file(&file.filename, hash);
    Ok((CreateAttachment::bytes(bytes, file.filename.to_string()), print))
}

async fn message(
    cx: &ModalCtx<'_>,
    caller: Caller<'_>,
    listing: &Listing,
    link: Option<&str>,
    video: Option<CreateAttachment<'static>>,
) -> Result<CreateMessage<'static>, HandlerError> {
    let trades = history::load(&cx.app.db, listing.member()).await?;
    let history = line(&trades, caller.joined());
    let name = caller.member.display_name();
    let message = render::first_message(listing, name, &history, link).to_message();
    Ok(match video {
        Some(video) => message.add_file(video),
        None => message,
    })
}

async fn create(
    cx: &ModalCtx<'_>,
    settings: &MarketSettingsRow,
    caller: Caller<'_>,
    listing: &Listing,
    extras: Extras<'_>,
) -> Outcome {
    let http = &cx.ctx.http;
    let Some(forum) = settings.forum_id.map(|id| ChannelId::new(as_u64(id))) else {
        return Outcome::Failed(Refusal::NotSetUp.into());
    };

    let link = extras.link.as_deref();
    let mut prints: Vec<Print> = link.and_then(Print::of_link).into_iter().collect();
    let mut files = Vec::new();
    for file in extras.video.into_iter().chain(extras.others) {
        match download(&cx.app.http, file).await {
            Ok((file, print)) => {
                files.push(file);
                prints.push(print);
            },
            Err(error) => return Outcome::Failed(error),
        }
    }
    let others = files.split_off(usize::from(extras.video.is_some()));
    let first = match message(cx, caller, listing, link, files.pop()).await {
        Ok(message) => message,
        Err(error) => return Outcome::Failed(error),
    };
    let tags = match tags::read(http, forum, listing, &settings.tags, &[]).await {
        Ok(tags) => tags::ids_of(&tags.kept()),
        Err(error) => return Outcome::Failed(error.into()),
    };

    let title = render::title(listing.kind, listing.country, &listing.item);
    let post = CreateForumPost::new(title, first)
        .auto_archive_duration(AutoArchiveDuration::OneWeek)
        .set_applied_tags(tags);
    let thread = match forum.create_forum_post(http, post).await {
        Ok(thread) => thread.id,
        // After a passing error or an unreadable answer the post may exist.
        Err(error)
            if is_transient(&error) || matches!(error, serenity::Error::Json(_)) =>
        {
            return Outcome::Unclear(error.into());
        },
        Err(error) => return Outcome::Failed(error.into()),
    };

    let failed = match finish(cx, listing, thread, others, &prints).await {
        Ok(true) => return Outcome::Live(thread),
        Ok(false) => None,
        Err(error) => {
            // It may be saved already, with only the answer lost.
            let id = as_i64(thread.get());
            if matches!(store::by_thread(&cx.app.db, id).await, Ok(Some(_))) {
                return Outcome::Live(thread);
            }
            Some(error)
        },
    };
    // Without this a second try would leave two posts.
    if let Err(gone) = thread.widen().delete(http, Some("Post not finished")).await
        && !forum::is_gone(&gone)
    {
        warn!(error = ?gone, %thread, "unfinished market post not deleted");
        return Outcome::Unclear(failed.unwrap_or_else(|| gone.into()));
    }
    failed.map_or(Outcome::Closed, Outcome::Failed)
}

async fn finish(
    cx: &ModalCtx<'_>,
    listing: &Listing,
    thread: ThreadId,
    others: Vec<CreateAttachment<'static>>,
    prints: &[Print],
) -> Result<bool, HandlerError> {
    if !others.is_empty() {
        let message = CreateMessage::new().files(others);
        thread.widen().send_message(&cx.ctx.http, message).await?;
    }

    let id = as_i64(thread.get());
    let mut tx = cx.app.db.begin().await?;
    if !store::opened(&mut *tx, listing.id, id).await? {
        return Ok(false);
    }
    let posted = Listing { thread: Some(id), ..listing.clone() };
    let entry = Entry::new("New post")
        .member("Owner", listing.owner)
        .listing(&posted)
        .body(&render::description(listing));
    let key = format!("posted:{}", listing.id);
    log::write(&mut tx, listing.guild, listing.slot, &key, &entry).await?;

    let hashes: Vec<_> = prints.iter().map(|print| print.hash.clone()).collect();
    store::remember(&mut tx, listing.id, &hashes).await?;
    let found = store::reused(&mut tx, listing, &hashes).await?;
    if let Some(entry) = log::reused(&posted, prints, &found) {
        let key = format!("reused:{}", listing.id);
        log::write(&mut tx, listing.guild, listing.slot, &key, &entry).await?;
    }
    tx.commit().await?;
    Ok(true)
}
