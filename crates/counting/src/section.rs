use async_trait::async_trait;
use contracts::privacy::is_allowed;
use contracts::profile::Field;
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
use zayden_core::{FormatNum, as_i64};

use crate::stats;

pub static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.counting",
        label: "Counting",
        description: "Your counts and counting rank in this server.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 30,
};

/// Your own counts are always yours to see.
pub async fn may_see_counts(
    pool: &PgPool,
    viewer: UserId,
    user: UserId,
) -> Result<bool, ContractError> {
    Ok(viewer == user || is_allowed(pool, &INFO.feature, user).await?)
}

pub struct CountingSection;

#[async_trait]
impl ProfileSection for CountingSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let standing = stats::standing(
            cx.pool,
            cx.slot,
            as_i64(cx.guild.get()),
            as_i64(cx.user.get()),
        )
        .await?;
        Ok(standing.map(|standing| Section {
            fields: vec![
                Field { label: "Counts", value: standing.counts.format() },
                Field {
                    label: "Rank",
                    value: format!("#{}", standing.rank.format()),
                },
            ],
            ..Section::default()
        }))
    }
}
