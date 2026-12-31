use futures::TryStreamExt;
use serenity::all::{ChannelId, ForumTagId, GuildId, RoleId};
use sqlx::PgPool;
use zayden_app::config::{
    Area,
    FaqSettingsRow,
    SettingsStore,
    Shown,
    SupportSettingsRow,
    TicketSettingsRow,
    added,
    removed,
};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;
use zayden_app::state::AppState;
use zayden_core::{as_i64, as_u64};

const AREA: Area = Area::new("Support");

#[derive(Clone, Copy)]
pub struct TicketStores<'a> {
    pub support: &'a SettingsStore<SupportSettingsRow>,
    pub ticket: &'a SettingsStore<TicketSettingsRow>,
    pub faq: &'a SettingsStore<FaqSettingsRow>,
}

impl<'a> TicketStores<'a> {
    #[must_use]
    pub fn from_app(app: &'a AppState) -> Self {
        Self {
            support: &app.settings.support,
            ticket: &app.settings.ticket,
            faq: &app.settings.faq,
        }
    }
}

#[derive(Debug)]
pub struct TicketGuildRow {
    pub id: i64,
    pub thread_id: i32,
    pub support_channel_id: Option<i64>,
    pub support_role_ids: Vec<RoleId>,
    pub solved_tag_id: Option<i64>,
    pub closed_tag_id: Option<i64>,
    pub solved_archive_secs: i32,
}

impl TicketGuildRow {
    #[must_use]
    pub fn channel_id(&self) -> Option<ChannelId> {
        self.support_channel_id.map(|id| ChannelId::new(as_u64(id)))
    }

    #[must_use]
    pub fn role_ids(&self) -> &[RoleId] {
        &self.support_role_ids
    }

    #[must_use]
    pub fn solved_tag_id(&self) -> Option<ForumTagId> {
        self.solved_tag_id.map(|id| ForumTagId::new(as_u64(id)))
    }

    #[must_use]
    pub fn closed_tag_id(&self) -> Option<ForumTagId> {
        self.closed_tag_id.map(|id| ForumTagId::new(as_u64(id)))
    }

    #[must_use]
    pub fn state_tag_ids(&self) -> [Option<ForumTagId>; 2] {
        [self.solved_tag_id(), self.closed_tag_id()]
    }

    pub async fn get(
        stores: TicketStores<'_>,
        pool: &PgPool,
        guild_id: GuildId,
    ) -> sqlx::Result<Option<Self>> {
        let id = as_i64(guild_id.get());

        let Some(support) = stores.support.try_get(id).await? else {
            return Ok(None);
        };

        let thread_id = stores.ticket.get(id).await?.thread_id;

        let support_role_ids = SupportRoles::ids(pool, guild_id).await?;

        Ok(Some(Self {
            id,
            thread_id,
            support_channel_id: support.support_channel_id,
            support_role_ids,
            solved_tag_id: support.solved_tag_id,
            closed_tag_id: support.closed_tag_id,
            solved_archive_secs: support.solved_archive_secs,
        }))
    }

    pub async fn increment_thread_id(
        store: &SettingsStore<TicketSettingsRow>,
        id: GuildId,
    ) -> sqlx::Result<()> {
        store.update_unlogged(as_i64(id.get()), |row| row.thread_id += 1).await?;

        Ok(())
    }
}

pub struct SupportRoles;

impl SupportRoles {
    pub async fn ids(pool: &PgPool, guild_id: GuildId) -> sqlx::Result<Vec<RoleId>> {
        sqlx::query_scalar!(
            "SELECT role_id FROM guild_support_roles WHERE guild_id = $1 ORDER BY role_id",
            as_i64(guild_id.get())
        ).fetch(pool).map_ok(|id| RoleId::new(as_u64(id))).try_collect()
        .await
    }

    pub async fn add(
        pool: &PgPool,
        guild_id: GuildId,
        role_id: RoleId,
        by: Editor,
    ) -> sqlx::Result<bool> {
        let guild_id = as_i64(guild_id.get());

        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild_id).await?;

        ensure_guild(&mut *tx, guild_id).await?;

        let inserted = sqlx::query!(
            "INSERT INTO guild_support_roles (guild_id, role_id) VALUES ($1, $2) \
             ON CONFLICT (guild_id, role_id) DO NOTHING",
            guild_id,
            as_i64(role_id.get())
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if inserted == 1 {
            let line = added(Self::line(role_id));
            AREA.log(&mut tx, guild_id, by, &[line]).await?;
        }
        tx.commit().await?;

        Ok(inserted == 1)
    }

    pub async fn remove(
        pool: &PgPool,
        guild_id: GuildId,
        role_id: RoleId,
        by: Editor,
    ) -> sqlx::Result<bool> {
        let guild_id = as_i64(guild_id.get());

        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild_id).await?;

        let deleted = sqlx::query!(
            "DELETE FROM guild_support_roles WHERE guild_id = $1 AND role_id = $2",
            guild_id,
            as_i64(role_id.get())
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if deleted == 1 {
            let line = removed(Self::line(role_id));
            AREA.log(&mut tx, guild_id, by, &[line]).await?;
        }
        tx.commit().await?;

        Ok(deleted == 1)
    }

    fn line(role_id: RoleId) -> String {
        format!("support role {}", Shown::role(Some(as_i64(role_id.get()))))
    }
}
