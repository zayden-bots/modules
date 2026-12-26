use serenity::all::{ChannelId, GuildId, UserId};
use sqlx::{FromRow, PgPool};
use zayden_app::config::SettingsStore;
use zayden_app::config::tables::SuggestionsSettingsRow;
use zayden_app::restrictions::{self, Action};
use zayden_core::{as_i64, as_u64};

use crate::ReviewThresholds;

#[derive(FromRow)]
pub struct SuggestionsGuildRow {
    pub id: i64,
    pub suggestions_channel_id: Option<i64>,
    pub review_channel_id: Option<i64>,
    pub promote_threshold: i32,
    pub demote_threshold: i32,
}

impl SuggestionsGuildRow {
    #[must_use]
    pub const fn thresholds(&self) -> ReviewThresholds {
        ReviewThresholds::new(self.promote_threshold, self.demote_threshold)
    }

    #[must_use]
    pub fn channel_id(&self) -> Option<ChannelId> {
        self.suggestions_channel_id.map(|id| ChannelId::new(as_u64(id)))
    }

    #[must_use]
    pub fn review_channel_id(&self) -> Option<ChannelId> {
        self.review_channel_id.map(|id| ChannelId::new(as_u64(id)))
    }

    pub async fn get(
        settings: &SettingsStore<SuggestionsSettingsRow>,
        id: GuildId,
    ) -> sqlx::Result<Option<Self>> {
        Ok(settings.try_get(as_i64(id.get())).await?.map(|row| Self {
            id: row.guild_id,
            suggestions_channel_id: row.suggestions_channel_id,
            review_channel_id: row.review_channel_id,
            promote_threshold: row.promote_threshold,
            demote_threshold: row.demote_threshold,
        }))
    }
}

pub(crate) async fn may_suggest(
    pool: &PgPool,
    guild: GuildId,
    author: UserId,
) -> sqlx::Result<bool> {
    let (guild, author) = (as_i64(guild.get()), as_i64(author.get()));
    let restricted =
        restrictions::is_restricted(pool, guild, author, Action::Suggestion).await?;
    Ok(!restricted)
}
