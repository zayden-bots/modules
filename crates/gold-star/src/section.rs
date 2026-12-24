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
use zayden_core::{FormatNum, as_i64};

use crate::GoldStarRow;

pub static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.gold_star",
        label: "Gold stars",
        description: "How many gold stars you have and have given.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 60,
};

pub struct GoldStarSection;

#[async_trait]
impl ProfileSection for GoldStarSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let user = as_i64(cx.user.get());
        let Some(row) = GoldStarRow::get_row(cx.pool, cx.slot, user).await? else {
            return Ok(None);
        };
        if row.number_of_stars == 0 && row.given_stars == 0 {
            return Ok(None);
        }

        let fields = vec![
            Field { label: "Stars", value: row.number_of_stars.format() },
            Field { label: "Given", value: row.given_stars.format() },
        ];
        Ok(Some(Section { fields, ..Section::default() }))
    }
}
