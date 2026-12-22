use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

use deadlock_api::Priority;
use deadlock_api::model::Rank;
use futures::StreamExt;
use serenity::all::{ApplicationId, ChannelId};
use tracing::warn;
use zayden_core::{CronCtx, Post};

use crate::client::DeadlockApi;
use crate::db::squad_channel::{self, SquadTarget};
use crate::embeds;
use crate::error::Result;
use crate::rank_poll::SquadEvent;

const CONCURRENCY: usize = 5;

pub(crate) async fn rank_names(api: &DeadlockApi) -> Vec<Rank> {
    match api.ranks(Priority::Background).await {
        Ok(fetched) => (*fetched.value).clone(),
        Err(e) => {
            warn!(error = ?e, "deadlock: rank names unavailable for squad posts");
            Vec::new()
        },
    }
}

pub async fn deliver(
    cx: &CronCtx,
    api: &DeadlockApi,
    events: Vec<SquadEvent>,
) -> Result<usize> {
    let mut targets: HashMap<i64, Vec<SquadTarget>> = HashMap::new();
    let mut by_guild: BTreeMap<i64, (i64, ApplicationId, Vec<SquadEvent>)> =
        BTreeMap::new();

    for event in events {
        let found = match targets.entry(event.discord_id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry
                .insert(squad_channel::targets_for(&cx.db, event.discord_id).await?),
        };

        for target in found.iter() {
            by_guild
                .entry(target.guild_id)
                .or_insert_with(|| {
                    (target.channel_id, target.application_id, Vec::new())
                })
                .2
                .push(event);
        }
    }

    if by_guild.is_empty() {
        return Ok(0);
    }

    let ranks = rank_names(api).await;
    let mut posts = Vec::new();

    for (guild_id, (channel_id, application_id, guild_events)) in by_guild {
        if channel_id == 0 {
            continue;
        }

        let message = embeds::squad_post(&guild_events, &ranks);
        posts.push(post(cx, guild_id, channel_id, application_id, message));
    }

    let sent = futures::stream::iter(posts)
        .buffer_unordered(CONCURRENCY)
        .collect::<Vec<_>>()
        .await;

    Ok(sent.into_iter().filter(|ok| *ok).count())
}

async fn post(
    cx: &CronCtx,
    guild_id: i64,
    channel_id: i64,
    application_id: ApplicationId,
    message: Post<'static>,
) -> bool {
    let channel = ChannelId::new(channel_id.cast_unsigned());

    match cx.webhooks.send(channel, application_id, &message).await {
        Ok(_) => true,
        Err(e) => {
            warn!(
                error = ?e,
                guild_id,
                "deadlock: failed to post squad events; they are not retried"
            );
            false
        },
    }
}
