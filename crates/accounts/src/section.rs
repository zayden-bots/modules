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
use zayden_core::as_i64;

use crate::links::AccountLink;

const MAX_FIELDS: usize = 3;

pub static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.accounts",
        label: "Linked accounts",
        description: "Which platforms you linked, such as Steam.",
        group: PrivacyGroup::Profile,
        default: false,
    },
    order: 100,
};

/// Names the linked platforms only: an id would lead to the account itself.
pub struct AccountsSection;

#[async_trait]
impl ProfileSection for AccountsSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let links = AccountLink::list_for_user(cx.pool, as_i64(cx.user.get()))
            .await
            .map_err(|error| ContractError::Other(Box::new(error)))?;
        let fields: Vec<_> = links
            .iter()
            .take(MAX_FIELDS)
            .map(|link| Field {
                label: link.provider.label(),
                value: "Linked".to_owned(),
            })
            .collect();
        Ok((!fields.is_empty()).then(|| Section { fields, ..Section::default() }))
    }
}
