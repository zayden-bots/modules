use std::collections::HashMap;

use serenity::all::{EditInteractionResponse, ResolvedValue};
use songbird::tracks::TrackHandle;

use super::MusicCtx;
use crate::error::{MusicError, Result};
use crate::track::ResolvedTrack;
use crate::{permissions, voice};

enum Outcome {
    Skipped {
        old_handle: Option<TrackHandle>,
        next: Option<Box<ResolvedTrack>>,
        generation: u64,
        forced: bool,
    },
    VoteRegistered {
        have: usize,
        needed: usize,
    },
}

pub(super) async fn run(
    ctx: &MusicCtx<'_>,
    mut options: HashMap<&str, ResolvedValue<'_>>,
) -> Result<()> {
    ctx.interaction.defer(ctx.http).await?;

    let force =
        matches!(options.remove("force"), Some(ResolvedValue::Boolean(true)));

    let user_id = ctx.interaction.user().id;
    let bot_channel = ctx.bot_channel()?;
    if ctx.channel_of(user_id) != Some(bot_channel) {
        return Err(MusicError::UserNotInVoice);
    }

    let settings = ctx.settings().await?;
    let control = ctx.require_control(&settings).await;
    let privileged = control.is_ok();
    if force {
        control?;
    }
    let listeners = ctx.listeners(bot_channel);
    let needed = permissions::vote_threshold(listeners.len());

    let player = ctx.music.get(ctx.guild_id).ok_or(MusicError::NothingPlaying)?;

    let outcome = {
        let mut guard = player.lock().await;
        let now = guard.current.as_ref().ok_or(MusicError::NothingPlaying)?;
        let is_requester = now.track.requested_by == user_id;
        let alone = listeners.len() <= 1;

        let can_skip_now = force || privileged || is_requester || alone || {
            guard.skip_votes.insert(user_id);
            permissions::votes_present(&guard.skip_votes, &listeners) >= needed
        };

        if can_skip_now {
            guard.clear_radio();
            let old_handle = guard.current.as_ref().map(|now| now.handle.clone());
            let next = guard.advance_queue().map(Box::new);
            Outcome::Skipped {
                old_handle,
                next,
                generation: guard.generation,
                forced: force,
            }
        } else {
            Outcome::VoteRegistered {
                have: permissions::votes_present(&guard.skip_votes, &listeners),
                needed,
            }
        }
    };

    let message = match outcome {
        Outcome::Skipped { old_handle, next, generation, forced } => {
            let started_next = next.is_some();
            voice::stop_current_and_start(
                &ctx.playback(),
                ctx.guild_id,
                old_handle,
                next.map(|track| *track),
                generation,
            )
            .await?;
            let verb = if forced { "Force-skipped" } else { "Skipped" };
            if started_next {
                format!("{verb}. Playing the next track.")
            } else {
                format!("{verb}. The queue is now empty.")
            }
        },
        Outcome::VoteRegistered { have, needed } => {
            format!("Vote to skip: {have}/{needed}")
        },
    };

    ctx.interaction
        .edit_response(ctx.http, EditInteractionResponse::new().content(message))
        .await?;

    Ok(())
}
