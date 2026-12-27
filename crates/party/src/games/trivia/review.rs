use std::collections::{HashMap, HashSet};

use serenity::all::{
    CreateAllowedMentions,
    CreateMessage,
    EditMessage,
    GenericChannelId,
    MessageId,
    MessageReference,
    MessageReferenceKind,
    UserId,
};
use serenity::http::Http;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::{as_i64, as_u64, edit_if_present};

use super::render::{
    Rendered,
    letter,
    render_review,
    render_review_auto,
    render_review_correct,
    render_review_done,
    render_winners,
};
use crate::error::Result;
use crate::prompt::Trivia;
use crate::state::PartyState;
use crate::trivia::grade::{LiveVerdict, PendingGroup, is_accepted, live_verdict};
use crate::trivia::store::ReviewPost;
use crate::trivia::{Answer, Response, Round, Verdict, store};

fn response_text(round: &Round, response: &Response) -> String {
    match (response, &round.question.format) {
        (Response::Text(text), _) => text.clone(),
        (Response::Choice(i), Trivia::Choice { choices, .. }) => {
            format!("{}. {}", letter(*i), choices.get(*i).map_or("", String::as_str))
        },
        (Response::Choice(i), Trivia::Open { .. }) => letter(*i).to_owned(),
    }
}

pub(crate) async fn post_live(
    state: &PartyState,
    http: &Http,
    pool: &PgPool,
    round: &Round,
    user_id: i64,
    response: &Response,
) -> Result<()> {
    let verdict =
        live_verdict(&round.question, &round.key(), response, &state.verdicts);
    if verdict == LiveVerdict::Incorrect {
        return Ok(());
    }

    let settings = state.settings.get(pool, round.guild_id, round.slot).await?;
    let Some(channel) = settings.trivia.review_channel_id else {
        return Ok(());
    };

    let text = response_text(round, response);
    let rendered = match verdict {
        LiveVerdict::Review => render_review(round, &text, &[user_id]),
        LiveVerdict::Correct if settings.trivia.review_correct => {
            render_review_correct(round, &text, user_id)
        },
        LiveVerdict::Correct | LiveVerdict::Incorrect => return Ok(()),
    };

    post_one(http, pool, round, channel, user_id, rendered).await.map(|_| ())
}

async fn post_one(
    http: &Http,
    pool: &PgPool,
    round: &Round,
    channel: i64,
    user_id: i64,
    rendered: Rendered,
) -> Result<bool> {
    let (embed, components) = rendered;
    let posted = GenericChannelId::new(as_u64(channel))
        .send_message(http, CreateMessage::new().embed(embed).components(components))
        .await;
    match posted {
        Ok(message) => {
            store::set_review_post(
                pool,
                round.id,
                &[user_id],
                channel,
                as_i64(message.id.get()),
            )
            .await?;
            Ok(true)
        },
        Err(error) => {
            tracing::warn!(
                ?error,
                round_id = round.id,
                "trivia live review post failed"
            );
            Ok(false)
        },
    }
}

pub(crate) async fn backfill(
    state: &PartyState,
    http: &Http,
    pool: &PgPool,
    slot: Slot,
    application_id: i64,
) -> Result<()> {
    for round in store::rounds_awaiting_review(pool, slot, application_id).await? {
        let channel = state
            .settings
            .get(pool, round.guild_id, round.slot)
            .await?
            .trivia
            .review_channel_id;
        let Some(channel) = channel else {
            continue;
        };
        for (user_id, text) in store::awaiting_review(pool, round.id).await? {
            let verdict = live_verdict(
                &round.question,
                &round.key(),
                &Response::Text(text.clone()),
                &state.verdicts,
            );
            if verdict != LiveVerdict::Review {
                continue;
            }
            let rendered = render_review(&round, &text, &[user_id]);
            if !post_one(http, pool, &round, channel, user_id, rendered).await? {
                break;
            }
        }
    }
    Ok(())
}

pub(crate) async fn post_unreviewed(
    state: &PartyState,
    http: &Http,
    pool: &PgPool,
    round: &Round,
    remaining: Vec<PendingGroup>,
) -> Result<Vec<(i64, bool)>> {
    let channel = match state.settings.get(pool, round.guild_id, round.slot).await {
        Ok(settings) => settings.trivia.review_channel_id,
        Err(error) => {
            tracing::warn!(?error, round_id = round.id, "trivia settings failed");
            None
        },
    };

    let unposted: HashSet<i64> =
        store::unposted(pool, round.id).await?.into_iter().collect();

    let mut incorrect = Vec::new();
    for group in remaining {
        let users: Vec<i64> =
            group.users.into_iter().filter(|u| unposted.contains(u)).collect();
        if users.is_empty() {
            continue;
        }
        let Some(channel) = channel else {
            incorrect.extend(users.iter().map(|user| (*user, false)));
            continue;
        };
        let (embed, components) = render_review(round, &group.sample, &users);
        let posted = GenericChannelId::new(as_u64(channel))
            .send_message(
                http,
                CreateMessage::new().embed(embed).components(components),
            )
            .await;
        match posted {
            Ok(message) => {
                store::set_review_post(
                    pool,
                    round.id,
                    &users,
                    channel,
                    as_i64(message.id.get()),
                )
                .await?;
            },
            Err(error) => {
                tracing::warn!(
                    ?error,
                    round_id = round.id,
                    "trivia review post failed"
                );
                incorrect.extend(users.iter().map(|user| (*user, false)));
            },
        }
    }
    Ok(incorrect)
}

async fn edit_posts(
    http: &Http,
    pool: &PgPool,
    round: &Round,
    graded: &[(i64, bool)],
    skip: impl Fn(&ReviewPost) -> bool,
    render: impl Fn(&str, bool) -> Rendered,
) {
    let users: Vec<i64> = graded.iter().map(|(user, _)| *user).collect();
    let verdicts: HashMap<i64, bool> = graded.iter().copied().collect();
    let posts = match store::review_posts(pool, round.id, &users).await {
        Ok(posts) => posts,
        Err(error) => {
            tracing::warn!(?error, round_id = round.id, "trivia review edit failed");
            return;
        },
    };

    let mut seen = HashSet::new();
    for post in posts {
        if skip(&post) || !seen.insert(post.message_id) {
            continue;
        }
        let correct = verdicts.get(&post.user_id).copied().unwrap_or_default();
        let (embed, components) = render(&post.text, correct);
        let edited = edit_if_present(
            http,
            GenericChannelId::new(as_u64(post.channel_id)),
            MessageId::new(as_u64(post.message_id)),
            EditMessage::new().embed(embed).components(components),
        )
        .await;
        if let Err(error) = edited {
            tracing::warn!(?error, round_id = round.id, "trivia review edit failed");
        }
    }
}

pub(crate) async fn mark_posts_auto(
    http: &Http,
    pool: &PgPool,
    round: &Round,
    graded: &[(i64, bool)],
) {
    edit_posts(
        http,
        pool,
        round,
        graded,
        |post| is_accepted(&round.question, &post.text),
        |text, correct| render_review_auto(round, text, correct),
    )
    .await;
}

pub(crate) async fn mark_posts_staff(
    http: &Http,
    pool: &PgPool,
    round: &Round,
    graded: &[(i64, bool)],
    staff: u64,
    skip: MessageId,
) {
    edit_posts(
        http,
        pool,
        round,
        graded,
        |post| post.message_id == as_i64(skip.get()),
        |text, correct| render_review_done(round, text, correct, staff, false),
    )
    .await;
}

pub(crate) async fn announce_winners(
    state: &PartyState,
    http: &Http,
    round: &Round,
    answers: &[Answer],
) {
    let winners: Vec<u64> = answers
        .iter()
        .filter(|answer| answer.verdict == Verdict::Correct)
        .map(|answer| as_u64(answer.user_id))
        .collect();
    let pending =
        answers.iter().filter(|answer| answer.verdict == Verdict::Pending).count();
    let channel = GenericChannelId::new(as_u64(round.channel_id));
    let allowed: Vec<UserId> =
        winners.iter().take(30).map(|id| UserId::new(*id)).collect();

    let mut message = CreateMessage::new()
        .content(render_winners(state, round, &winners, pending))
        .allowed_mentions(CreateAllowedMentions::new().users(allowed));
    if let Some(id) = round.message_id {
        message = message.reference_message(
            MessageReference::new(MessageReferenceKind::Default, channel)
                .message_id(MessageId::new(as_u64(id)))
                .fail_if_not_exists(false),
        );
    }

    if let Err(error) = channel.send_message(http, message).await {
        tracing::warn!(?error, round_id = round.id, "trivia winners post failed");
    }
}
