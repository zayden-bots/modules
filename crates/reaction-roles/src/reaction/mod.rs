use serenity::all::{Http, Reaction};
use sqlx::PgPool;
use tracing::warn;
use zayden_app::role_grants::{RuleRef, Source};
use zayden_core::{Give, Identity, RoleError, grant_now, strip_now};

use crate::{ReactionRole, ReactionRoleError, Result};

pub struct ReactionRoleReaction;

impl ReactionRole {
    /// The name under which the role's grants are recorded.
    fn rule_name(&self) -> String {
        format!("{}:{}", self.message_id, self.emoji)
    }

    const fn rule<'a>(&self, me: Identity, name: &'a str) -> RuleRef<'a> {
        RuleRef {
            guild: self.guild_id,
            slot: me.slot,
            source: Source::Reaction,
            rule: name,
        }
    }

    /// A refusal is the server's setup, not a failure of the handler.
    fn settle<T>(&self, result: std::result::Result<T, RoleError>) -> Result<()> {
        match result {
            Ok(_) => Ok(()),
            Err(RoleError::Refused(refusal)) => {
                warn!(
                    guild_id = self.guild_id,
                    message_id = self.message_id,
                    role_id = self.role_id,
                    %refusal,
                    "reaction role not changed"
                );
                Ok(())
            },
            Err(error @ (RoleError::Discord(_) | RoleError::Db(_))) => {
                Err(error.into())
            },
        }
    }
}

impl ReactionRoleReaction {
    pub async fn reaction_add(
        http: &Http,
        reaction: &Reaction,
        pool: &PgPool,
        me: Identity,
    ) -> Result<()> {
        if reaction.member.as_ref().is_some_and(|member| member.user.bot()) {
            return Ok(());
        }

        let emoji = reaction.emoji.to_string();
        let Some(reaction_role) =
            ReactionRole::row(pool, reaction.message_id, &emoji).await?
        else {
            return Ok(());
        };
        let member =
            reaction.member.as_ref().ok_or(ReactionRoleError::MissingGuildId)?;

        let name = reaction_role.rule_name();
        let granted =
            grant_now(http, pool, me, reaction_role.rule(me, &name), Give {
                user: member.user.id,
                role: reaction_role.role_id(),
                held: Some(&member.roles),
                reason: None,
            })
            .await;
        reaction_role.settle(granted)
    }

    pub async fn reaction_remove(
        http: &Http,
        reaction: &Reaction,
        pool: &PgPool,
        me: Identity,
    ) -> Result<()> {
        if reaction.user_id == Some(me.user_id) {
            return Ok(());
        }

        let Some(reaction_role) = ReactionRole::row(
            pool,
            reaction.message_id,
            &reaction.emoji.to_string(),
        )
        .await?
        else {
            return Ok(());
        };
        let user_id = reaction.user_id.ok_or(ReactionRoleError::MissingUserId)?;

        let name = reaction_role.rule_name();
        let stripped = strip_now(
            http,
            pool,
            reaction_role.rule(me, &name),
            user_id,
            reaction_role.role_id(),
        )
        .await;
        reaction_role.settle(stripped)
    }
}
