use serenity::all::{Colour, VoiceState};
use zayden_app::config::LoggingSettingsRow;
use zayden_app::mod_log::{Source, channel};
use zayden_app::presence::VoiceMove;
use zayden_app::state::AppState;
use zayden_core::mod_log::Entry;
use zayden_core::{HandlerError, as_i64, as_u64, jiff_to_serenity};

use crate::queue::{Actor, Item};

pub async fn moved(
    app: &AppState,
    moved: &VoiceMove,
    state: &VoiceState,
) -> Result<Option<Item>, HandlerError> {
    let Some(entry) = entry(moved, state) else {
        return Ok(None);
    };
    if channel(&app.db, moved.guild, Source::Voice).await?.is_none() {
        return Ok(None);
    }
    let settings = app.settings.logging.get(moved.guild).await?;
    let places: Vec<_> = [moved.from, moved.to]
        .into_iter()
        .flatten()
        .map(|channel| app.categories.around(moved.guild, channel))
        .collect();
    if left_out(&settings, state, &places) {
        return Ok(None);
    }
    let by = state.member.as_ref().map_or_else(
        || Actor::unknown(state.user_id),
        |member| Actor::seen(&member.user),
    );
    let entry = entry.at(jiff_to_serenity(moved.at).map_err(HandlerError::new)?);
    Ok(Some(Item { source: Source::Voice, by: Some(by), entry }))
}

fn entry(moved: &VoiceMove, state: &VoiceState) -> Option<Entry> {
    let (title, colour, channels) = match (moved.from, moved.to) {
        (None, Some(to)) => ("Joined voice", Colour::BLURPLE, vec![("Channel", to)]),
        (Some(from), None) => {
            ("Left voice", Colour::LIGHT_GREY, vec![("Channel", from)])
        },
        (Some(from), Some(to)) if from != to => {
            let both = vec![("From", from), ("To", to)];
            ("Switched voice channel", Colour::BLURPLE, both)
        },
        // Muted, deafened or streaming.
        _ => return None,
    };
    let entry = Entry::new(title).colour(colour);
    let entry = match &state.member {
        Some(member) => entry.named("Member", moved.user, &member.user.name),
        None => entry.member("Member", moved.user),
    };
    Some(channels.into_iter().fold(entry, |entry, (label, channel)| {
        let id = as_u64(channel);
        entry.line(label, format!("<#{id}> (`{id}`)"))
    }))
}

fn left_out(
    settings: &LoggingSettingsRow,
    state: &VoiceState,
    places: &[Vec<i64>],
) -> bool {
    let has_role = state.member.as_ref().is_some_and(|member| {
        member
            .roles
            .iter()
            .any(|role| settings.ignored_role_ids.contains(&as_i64(role.get())))
    });
    has_role
        || settings.ignored_user_ids.contains(&as_i64(state.user_id.get()))
        || places.iter().all(|place| {
            place.iter().any(|id| settings.ignored_channel_ids.contains(id))
        })
}
