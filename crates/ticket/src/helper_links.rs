use std::collections::HashMap;

use serenity::all::{GuildId, UserId};
use sqlx::{PgExecutor, PgPool};
use zayden_app::config::{Area, Shown, added, edited, removed};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;
use zayden_core::{as_i64, as_u64};

const AREA: Area = Area::new("Support");

pub struct HelperLink {
    pub user_id: UserId,
    pub link: String,
}

pub struct HelperLinks;

impl HelperLinks {
    pub async fn list(
        executor: impl PgExecutor<'_>,
        guild_id: GuildId,
    ) -> sqlx::Result<Vec<HelperLink>> {
        let rows = sqlx::query!(
            "SELECT user_id, link FROM guild_helper_links WHERE guild_id = $1 \
             ORDER BY user_id",
            as_i64(guild_id.get())
        )
        .fetch_all(executor)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| HelperLink {
                user_id: UserId::new(as_u64(r.user_id)),
                link: r.link,
            })
            .collect())
    }

    pub async fn map(
        executor: impl PgExecutor<'_>,
        guild_id: GuildId,
    ) -> sqlx::Result<HashMap<UserId, String>> {
        Ok(Self::list(executor, guild_id)
            .await?
            .into_iter()
            .map(|l| (l.user_id, l.link))
            .collect())
    }

    pub async fn set(
        pool: &PgPool,
        guild_id: GuildId,
        user_id: UserId,
        link: &str,
        by: Editor,
    ) -> sqlx::Result<()> {
        let guild = as_i64(guild_id.get());

        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild).await?;
        let old = Self::map(&mut *tx, guild_id).await?.remove(&user_id);

        ensure_guild(&mut *tx, guild).await?;

        sqlx::query!(
            "INSERT INTO guild_helper_links (guild_id, user_id, link) \
             VALUES ($1, $2, $3) \
             ON CONFLICT (guild_id, user_id) DO UPDATE SET link = EXCLUDED.link",
            guild,
            as_i64(user_id.get()),
            link
        )
        .execute(&mut *tx)
        .await?;

        let line = match old {
            None => Some(added(Self::line(user_id, link))),
            Some(old) if old != link => Some(edited(Self::line(user_id, link))),
            Some(_) => None,
        };
        AREA.log(&mut tx, guild, by, line.as_slice()).await?;
        tx.commit().await?;

        Ok(())
    }

    pub async fn remove(
        pool: &PgPool,
        guild_id: GuildId,
        user_id: UserId,
        by: Editor,
    ) -> sqlx::Result<bool> {
        let guild = as_i64(guild_id.get());

        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild).await?;

        let old = sqlx::query_scalar!(
            "DELETE FROM guild_helper_links WHERE guild_id = $1 AND user_id = $2 \
             RETURNING link",
            guild,
            as_i64(user_id.get())
        )
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(link) = &old {
            let line = removed(Self::line(user_id, link));
            AREA.log(&mut tx, guild, by, &[line]).await?;
        }
        tx.commit().await?;

        Ok(old.is_some())
    }

    fn line(user_id: UserId, link: &str) -> String {
        let user = Shown::members(&[as_i64(user_id.get())]);
        format!("support link of {user} {}", Shown::code(link))
    }
}
