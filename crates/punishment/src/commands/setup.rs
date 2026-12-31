use std::fmt::Write;

use serenity::all::{
    ChannelType,
    CommandOptionType,
    CreateCommandOption,
    EditInteractionResponse,
    GenericInteractionChannel,
    Permissions,
    Role,
};
use zayden_core::{InvocationCtx, as_i64, as_u64, optional_option, parse_options};

use crate::error::{PunishmentError, Result};
use crate::state::PunishmentState;

const NEEDED: Permissions = Permissions::VIEW_CHANNEL
    .union(Permissions::READ_MESSAGE_HISTORY)
    .union(Permissions::CREATE_PRIVATE_THREADS)
    .union(Permissions::SEND_MESSAGES_IN_THREADS)
    .union(Permissions::MANAGE_THREADS)
    .union(Permissions::EMBED_LINKS)
    .union(Permissions::ADD_REACTIONS);

pub(crate) fn definition() -> CreateCommandOption<'static> {
    CreateCommandOption::new(
        CommandOptionType::SubCommand,
        "punish",
        "Choose where punishments happen and who can set them",
    )
    .add_sub_option(
        CreateCommandOption::new(
            CommandOptionType::Channel,
            "channel",
            "Where the private threads are opened",
        )
        .channel_types(vec![ChannelType::Text]),
    )
    .add_sub_option(CreateCommandOption::new(
        CommandOptionType::Role,
        "role",
        "Who can use /punish",
    ))
}

pub(crate) async fn run(
    state: &PunishmentState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    let guild = cx.interaction.guild_id.ok_or(PunishmentError::GuildOnly)?;
    let mut options = parse_options(cx.options());
    let channel: Option<&GenericInteractionChannel> =
        optional_option(&mut options, "channel");
    let role: Option<&Role> = optional_option(&mut options, "role");

    cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

    let settings = state
        .set_settings(
            &cx.app.db,
            as_i64(guild.get()),
            cx.me.slot,
            channel.map(|channel| as_i64(channel.id().get())),
            role.map(|role| as_i64(role.id.get())),
            cx.editor(),
        )
        .await?;

    let mut text = format!(
        "**Channel:** {}\n**Who can punish:** {}",
        settings
            .channel_id
            .map_or_else(|| "not set".to_owned(), |id| format!("<#{}>", as_u64(id))),
        settings.role_id.map_or_else(
            || "nobody yet, pick a role".to_owned(),
            |id| format!("<@&{}>", as_u64(id))
        ),
    );
    let missing = channel
        .and_then(|channel| channel.base().app_permissions)
        .map(|held| NEEDED.difference(held))
        .filter(|missing| !missing.is_empty());
    if let Some(missing) = missing {
        _ = write!(text, "\n\nI still need these there: {missing}.");
    }

    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().content(text))
        .await?;
    Ok(())
}
