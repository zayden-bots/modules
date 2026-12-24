use std::collections::HashSet;

use contracts::Gathering;
use serenity::all::{GenericChannelId, GuildId, UserId};
use tracing::warn;
use zayden_app::applications::Slot;
use zayden_app::presence::Presence;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, Scope, as_i64};

fn is_seated_bot(presence: &Presence, guild: GuildId, user: UserId) -> bool {
    let (guild, user) = (as_i64(guild.get()), as_i64(user.get()));
    presence
        .channel_of(guild, user)
        .is_some_and(|channel| !presence.humans(guild, channel).contains(&user))
}

/// Who is at the event running in this channel, each once and without bots. Empty
/// when there is no event or it can't be read, so a game goes on without one.
pub async fn attendees(
    app: &AppState,
    caps: &Capabilities,
    guild: GuildId,
    slot: Slot,
    channel: GenericChannelId,
) -> Vec<UserId> {
    for (module, gathering) in
        caps.all::<dyn Gathering>(Scope::new(Some(guild), slot)).await
    {
        match gathering.attendees(app, guild, channel).await {
            Ok(Some(users)) => {
                let mut seen = HashSet::new();
                return users
                    .into_iter()
                    .filter(|user| {
                        seen.insert(*user)
                            && !is_seated_bot(&app.presence, guild, *user)
                    })
                    .collect();
            },
            Ok(None) => {},
            Err(error) => {
                warn!(module, %error, guild_id = %guild, "reading attendees failed");
            },
        }
    }
    Vec::new()
}
