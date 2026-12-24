use async_trait::async_trait;
use contracts::{ContractError, Gathering};
use serenity::all::{GenericChannelId, GuildId, UserId};
use zayden_app::state::AppState;
use zayden_core::{as_i64, as_u64};

use crate::party::row::PartyRow;

/// Who is around for a running watch party.
pub struct WatchParties;

#[async_trait]
impl Gathering for WatchParties {
    async fn attendees(
        &self,
        app: &AppState,
        guild: GuildId,
        channel: GenericChannelId,
    ) -> Result<Option<Vec<UserId>>, ContractError> {
        let invited = PartyRow::running_in(&app.db, guild, channel).await?;
        if invited.is_empty() {
            return Ok(None);
        }

        let guild_id = as_i64(guild.get());
        let in_voice = invited
            .iter()
            .filter_map(|(host, _)| app.presence.channel_of(guild_id, *host))
            .flat_map(|voice| app.presence.humans(guild_id, voice));

        let mut attendees = Vec::new();
        for id in invited
            .iter()
            .flat_map(|(host, guest)| [Some(*host), *guest])
            .flatten()
            .chain(in_voice)
        {
            let user = UserId::new(as_u64(id));
            if !attendees.contains(&user) {
                attendees.push(user);
            }
        }

        Ok(Some(attendees))
    }
}
