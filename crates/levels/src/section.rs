use async_trait::async_trait;
use contracts::privacy::is_allowed;
use contracts::profile::{Field, Progress};
use contracts::{
    ContractError,
    PrivacyFeature,
    PrivacyGroup,
    ProfileSection,
    Section,
    SectionCx,
    SectionInfo,
};
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_core::FormatNum;

use crate::{RankRow, XpRow, level_up_xp};

static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.levels",
        label: "Level",
        description: "Your level and XP in this server.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 10,
};

/// A member's level, XP and rank in one server.
pub struct LevelsSection;

#[async_trait]
impl ProfileSection for LevelsSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let Some(row) = XpRow::guild_get(cx.pool, cx.slot, cx.guild, cx.user)
            .await?
            .filter(|row| row.total_xp > 0)
        else {
            return Ok(None);
        };
        let rank =
            RankRow::guild_user_rank(cx.pool, cx.slot, cx.guild, cx.user).await?;

        let rank =
            rank.map(|rank| Field { label: "Rank", value: format!("#{rank}") });
        let xp = Field { label: "XP", value: row.total_xp.format() };
        Ok(Some(Section {
            fields: rank.into_iter().chain([xp]).collect(),
            progress: Some(Progress {
                label: format!("Level {}", row.level),
                done: i64::from(row.xp),
                of: i64::from(level_up_xp(row.level)),
            }),
            badges: Vec::new(),
        }))
    }
}

/// Whether `viewer` may see the level of `target`. Your own is always shown to you.
pub async fn may_see_level(
    pool: &PgPool,
    viewer: UserId,
    target: UserId,
) -> Result<bool, ContractError> {
    Ok(viewer == target || is_allowed(pool, &INFO.feature, target).await?)
}
