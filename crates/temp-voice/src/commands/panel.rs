use std::collections::HashMap;

use serenity::all::{
    CommandInteraction,
    CreateComponent,
    CreateMessage,
    EditInteractionResponse,
    GuildId,
    Http,
    ResolvedValue,
};

use crate::components::build_panel;
use crate::staff::is_staff;
use crate::{Result, TempVoiceError};

pub(super) async fn panel(
    http: &Http,
    interaction: &CommandInteraction,
    guild_id: GuildId,
    mut options: HashMap<&str, ResolvedValue<'_>>,
) -> Result<()> {
    interaction.defer_ephemeral(http).await?;

    let member = interaction.member().ok_or(TempVoiceError::MissingGuildId)?;

    if !is_staff(http, guild_id, member).await? {
        return Err(TempVoiceError::AdministratorRequired);
    }

    let Some(ResolvedValue::Channel(channel)) = options.remove("channel") else {
        return Err(TempVoiceError::IneligibleChannel);
    };
    let target = channel.id().expect_channel();

    let components = build_panel()
        .into_iter()
        .map(CreateComponent::ActionRow)
        .collect::<Vec<_>>();

    target
        .widen()
        .send_message(
            http,
            CreateMessage::new()
                .content(
                    "**Voice channel controls** - use these buttons to manage the voice channel you're connected to.",
                )
                .components(components),
        )
        .await?;

    interaction
        .edit_response(http, EditInteractionResponse::new().content("Panel posted."))
        .await?;

    Ok(())
}
