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
use zayden_app::stats::{self, StatPeriod, StatQuery};
use zayden_core::{FormatNum, as_i64};

use crate::board::TRIVIA_STAT;

static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.trivia",
        label: "Trivia",
        description: "Your correct trivia answers and your rank in this server.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 50,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct TriviaSection;

#[async_trait]
impl ProfileSection for TriviaSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let user = as_i64(cx.user.get());
        let query = StatQuery {
            slot: cx.slot,
            guild: Some(as_i64(cx.guild.get())),
            stats: &[TRIVIA_STAT],
            period: StatPeriod::All,
            start: None,
        };
        let values = stats::values(cx.pool, &query, &[user]).await?;
        let Some(&(_, correct)) = values.first() else {
            return Ok(None);
        };

        let mut fields =
            vec![Field { label: "Correct answers", value: correct.format() }];
        if let Some(rank) = stats::rank(cx.pool, &query, user).await? {
            fields
                .push(Field { label: "Rank", value: format!("#{}", rank.format()) });
        }
        Ok(Some(Section { fields, ..Section::default() }))
    }
}
