use async_trait::async_trait;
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
use deadlock_api::rank::badge_label;
use zayden_core::as_i64;

use crate::client::cached_ranks;
use crate::db::players;

pub static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.deadlock",
        label: "Deadlock rank",
        description: "Your Deadlock rank, from your linked Steam account.",
        group: PrivacyGroup::Profile,
        default: false,
    },
    order: 90,
};

/// Reads only what the rank poll stored, so it never waits for the Deadlock API.
pub struct DeadlockSection;

#[async_trait]
impl ProfileSection for DeadlockSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let badge = players::badge(cx.pool, as_i64(cx.user.get())).await?;
        let Some(badge) = badge.filter(|badge| badge.is_ranked()) else {
            return Ok(None);
        };
        let ranks = cached_ranks(cx.pool)
            .await
            .map_err(|error| ContractError::Other(Box::new(error)))?;
        // Without its name the label would be a bare number.
        if !ranks.iter().any(|rank| rank.tier == badge.tier()) {
            return Ok(None);
        }

        let fields =
            vec![Field { label: "Rank", value: badge_label(&ranks, badge) }];
        Ok(Some(Section { fields, ..Section::default() }))
    }
}
