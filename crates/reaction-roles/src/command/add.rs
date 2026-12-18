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
use zayden_core::{
    can_manage_roles,
    is_grantable,
    required_option,
    role_below_member,
};

use super::ReactionRoleCommand;
use crate::{ReactionRole, ReactionRoleError, Result};

impl ReactionRoleCommand {
    pub(super) async fn add(
        http: &Http,
        bot_id: UserId,
        pool: &PgPool,
        invoker: &Member,
        channel_id: GenericChannelId,
        reaction: ReactionType,
        mut options: HashMap<&str, ResolvedValue<'_>>,
    ) -> Result<()> {
        let guild_id = invoker.guild_id;
        let role: &Role = required_option(&mut options, "role")?;

        if !can_manage_roles(invoker.permissions) {
            return Err(ReactionRoleError::MissingManageRoles);
        }

        if !is_grantable(role) {
            return Err(ReactionRoleError::UnsafeRole);
        }

        if !role_below_member(http, guild_id, invoker, role).await? {
            return Err(ReactionRoleError::RoleAboveYou);
        }

        let bot = guild_id.member(http, bot_id).await?;
        if !role_below_member(http, guild_id, &bot, role).await? {
            return Err(ReactionRoleError::RoleAboveBot);
        }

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
            pool, guild_id, channel_id, message.id, role.id, &emoji,
        )
        .await?;

        message.react(http, reaction).await?;

        Ok(())
    }
}
