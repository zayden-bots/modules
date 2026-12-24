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

use crate::identity::JellyfinLinkRow;
use crate::stats::streak;

pub static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.jellyfin",
        label: "Watch streak",
        description: "Your current and longest watch streak.",
        group: PrivacyGroup::Profile,
        default: false,
    },
    order: 80,
};

pub struct JellyfinSection;

#[async_trait]
impl ProfileSection for JellyfinSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let Some(link) = JellyfinLinkRow::get(cx.pool, cx.user).await? else {
            return Ok(None);
        };

        let streak = streak::load(cx.pool, &link.jellyfin_user_id).await?;
        if streak.longest == 0 {
            return Ok(None);
        }

        Ok(Some(Section {
            fields: vec![
                Field { label: "Current streak", value: days(streak.current) },
                Field { label: "Longest streak", value: days(streak.longest) },
            ],
            ..Section::default()
        }))
    }
}

fn days(count: u32) -> String {
    if count == 1 { "1 day".to_owned() } else { format!("{count} days") }
}
