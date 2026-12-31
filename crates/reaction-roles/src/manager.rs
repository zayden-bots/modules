use serenity::all::{GenericChannelId, GuildId, MessageId, MessageLink, RoleId};
use sqlx::PgPool;
use sqlx::postgres::PgQueryResult;
use sqlx::prelude::FromRow;
use zayden_app::config::{Area, Shown, added, removed};
use zayden_app::mod_log::Editor;
use zayden_core::{as_i64, as_u64};

const AREA: Area = Area::new("Reaction roles");

fn described(link: MessageLink, role: i64, emoji: &str) -> String {
    // Any text parses as a `ReactionType`, so the emoji is never printed bare.
    let emoji = Shown::code(emoji);
    format!("{emoji} gives {} on {link}", Shown::role(Some(role)))
}

#[derive(FromRow)]
pub struct ReactionRole {
    pub id: i32,
    pub guild_id: i64,
    pub channel_id: i64,
    pub message_id: i64,
    pub role_id: i64,
    pub emoji: String,
}

impl ReactionRole {
    #[must_use]
    pub const fn guild_id(&self) -> GuildId {
        GuildId::new(as_u64(self.guild_id))
    }

    #[must_use]
    pub const fn channel_id(&self) -> GenericChannelId {
        GenericChannelId::new(as_u64(self.channel_id))
    }

    #[must_use]
    pub const fn message_id(&self) -> MessageId {
        MessageId::new(as_u64(self.message_id))
    }

    #[must_use]
    pub const fn role_id(&self) -> RoleId {
        RoleId::new(as_u64(self.role_id))
    }

    pub async fn create(
        pool: &PgPool,
        guild_id: GuildId,
        channel_id: GenericChannelId,
        message_id: MessageId,
        role_id: RoleId,
        emoji: &str,
        by: Editor,
    ) -> sqlx::Result<PgQueryResult> {
        let guild = as_i64(guild_id.get());
        let channel = as_i64(channel_id.get());
        let message = as_i64(message_id.get());
        let role = as_i64(role_id.get());

        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild).await?;
        let mapped = sqlx::query_scalar!(
            r#"SELECT EXISTS(
                SELECT 1 FROM reaction_roles
                WHERE guild_id = $1 AND message_id = $2 AND role_id = $3 AND emoji = $4
            ) AS "mapped!""#,
            guild,
            message,
            role,
            emoji
        )
        .fetch_one(&mut *tx)
        .await?;
        let result = sqlx::query!(
            "INSERT INTO
    reaction_roles (guild_id, channel_id, message_id, role_id, emoji)
VALUES
    ($1, $2, $3, $4, $5)",
            guild,
            channel,
            message,
            role,
            emoji
        )
        .execute(&mut *tx)
        .await?;
        if !mapped {
            let link = message_id.link(channel_id, Some(guild_id));
            let line = added(described(link, role, emoji));
            AREA.log(&mut tx, guild, by, &[line]).await?;
        }
        tx.commit().await?;

        Ok(result)
    }

    pub async fn rows(pool: &PgPool, guild_id: GuildId) -> sqlx::Result<Vec<Self>> {
        sqlx::query_as!(
            Self,
            "SELECT * FROM reaction_roles WHERE guild_id = $1",
            as_i64(guild_id.get())
        )
        .fetch_all(pool)
        .await
    }

    pub async fn row(
        pool: &PgPool,
        message_id: MessageId,
        emoji: &str,
    ) -> sqlx::Result<Option<Self>> {
        sqlx::query_as!(
            Self,
            "SELECT * FROM reaction_roles WHERE message_id = $1 AND emoji = $2",
            as_i64(message_id.get()),
            emoji
        )
        .fetch_optional(pool)
        .await
    }

    pub async fn delete(
        pool: &PgPool,
        guild_id: GuildId,
        channel_id: GenericChannelId,
        message_id: MessageId,
        emoji: &str,
        by: Editor,
    ) -> sqlx::Result<bool> {
        let guild = as_i64(guild_id.get());
        let channel = as_i64(channel_id.get());
        let message = as_i64(message_id.get());

        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild).await?;
        let mut roles = sqlx::query_scalar!(
            "DELETE FROM reaction_roles WHERE guild_id = $1 AND channel_id = $2 AND message_id = $3 AND emoji = $4
            RETURNING role_id",
            guild,
            channel,
            message,
            emoji
        )
        .fetch_all(&mut *tx)
        .await?;
        roles.sort_unstable();
        roles.dedup();
        let link = message_id.link(channel_id, Some(guild_id));
        let lines: Vec<_> = roles
            .iter()
            .map(|role| removed(described(link, *role, emoji)))
            .collect();
        AREA.log(&mut tx, guild, by, &lines).await?;
        tx.commit().await?;

        Ok(!lines.is_empty())
    }
}
