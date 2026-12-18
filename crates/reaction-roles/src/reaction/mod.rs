use serenity::all::{Http, Reaction};
use sqlx::PgPool;
use tracing::warn;
use zayden_core::is_safe_role;

use crate::{ReactionRole, ReactionRoleError, Result};

pub struct ReactionRoleReaction;

impl ReactionRoleReaction {
    pub async fn reaction_add(
        http: &Http,
        reaction: &Reaction,
        pool: &PgPool,
    ) -> Result<()> {
        if reaction.member.as_ref().is_some_and(|member| member.user.bot()) {
            return Ok(());
        }

        let emoji_string = reaction.emoji.to_string();
        let reaction_role =
            ReactionRole::row(pool, reaction.message_id, &emoji_string).await?;

        if let Some(reaction_role) = reaction_role {
            let member =
                reaction.member.as_ref().ok_or(ReactionRoleError::MissingGuildId)?;
            let guild_id =
                reaction.guild_id.ok_or(ReactionRoleError::MissingGuildId)?;
            let role_id = reaction_role.role_id();

            let role = guild_id.role(http, role_id).await?;
            let grantable = is_safe_role(
                guild_id.get(),
                role.id.get(),
                role.managed(),
                role.permissions,
            );

            if !grantable {
                warn!(
                    guild_id = guild_id.get(),
                    message_id = reaction.message_id.get(),
                    role_id = role_id.get(),
                    "reaction role has elevated permissions; not granted"
                );
                return Ok(());
            }

            member
                .add_role(
                    http,
                    role_id,
                    Some("User reacted to a reaction role reaction"),
                )
                .await?;
        }

        Ok(())
    }

    pub async fn reaction_remove(
        http: &Http,
        reaction: &Reaction,
        pool: &PgPool,
    ) -> Result<()> {
        if reaction.member.as_ref().is_some_and(|member| member.user.bot()) {
            return Ok(());
        }

        let reaction_role = ReactionRole::row(
            pool,
            reaction.message_id,
            &reaction.emoji.to_string(),
        )
        .await?;

        if let Some(reaction_role) = reaction_role {
            let user_id =
                reaction.user_id.ok_or(ReactionRoleError::MissingUserId)?;
            let member = reaction
                .guild_id
                .ok_or(ReactionRoleError::MissingGuildId)?
                .member(http, user_id)
                .await?;

            member
                .remove_role(
                    http,
                    reaction_role.role_id(),
                    Some("User removed their reaction role reaction"),
                )
                .await?;
        }

        Ok(())
    }
}
