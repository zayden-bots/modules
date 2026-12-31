use std::collections::HashMap;

use serenity::all::{
    CreateEmbed,
    CreateMessage,
    GenericChannelId,
    Http,
    Member,
    Mentionable,
    MessageId,
    ReactionType,
    ResolvedValue,
    Role,
    UserId,
};
use sqlx::PgPool;
use zayden_app::mod_log::Editor;
use zayden_core::{check_assignable, required_option};

use super::ReactionRoleCommand;
use crate::{ReactionRole, ReactionRoleError, Result};

impl ReactionRoleCommand {
    pub(super) async fn add(
        http: &Http,
        bot_id: UserId,
        pool: &PgPool,
        invoker: &Member,
        channel_id: GenericChannelId,
        mut options: HashMap<&str, ResolvedValue<'_>>,
        by: Editor,
    ) -> Result<()> {
        let guild_id = invoker.guild_id;
        let emoji: &str = required_option(&mut options, "emoji")?;
        let reaction = ReactionType::try_from(emoji)?;
        let role: &Role = required_option(&mut options, "role")?;

        check_assignable(http, guild_id, bot_id, invoker, role.id).await?;

        let message_id = match options.remove("message_id") {
            Some(ResolvedValue::String(id)) => {
                Some(MessageId::new(id.parse().map_err(|_e| {
                    ReactionRoleError::InvalidMessageId(id.to_string())
                })?))
            },
            _ => None,
        };

        let message = match message_id {
            Some(message_id) => channel_id.message(http, message_id).await?,
            None => {
                channel_id
                    .send_message(
                        http,
                        CreateMessage::new().embed(CreateEmbed::new().description(
                            format!("{} | {}", reaction, role.mention()),
                        )),
                    )
                    .await?
            },
        };

        let emoji = reaction.to_string();

        if ReactionRole::row(pool, message.id, &emoji).await?.is_some() {
            return Err(ReactionRoleError::DuplicateMapping(emoji));
        }

        ReactionRole::create(
            pool, guild_id, channel_id, message.id, role.id, &emoji, by,
        )
        .await?;

        message.react(http, reaction).await?;

        Ok(())
    }
}
