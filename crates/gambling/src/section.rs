use async_trait::async_trait;
use contracts::privacy::{is_allowed, section_feature};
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
use zayden_core::{Capabilities, FormatNum, as_i64};

pub static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.gambling",
        label: "Casino",
        description: "Your coins, gems and prestige.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 20,
};

/// Your own wallet is always yours to see.
pub async fn may_see_wallet(
    pool: &PgPool,
    viewer: UserId,
    user: UserId,
) -> Result<bool, ContractError> {
    Ok(viewer == user || is_allowed(pool, &INFO.feature, user).await?)
}

/// The level a wallet shows follows the choice for levels. Without that module there
/// is nothing to ask, so it stays hidden.
pub async fn may_see_level(
    pool: &PgPool,
    caps: &Capabilities,
    viewer: UserId,
    user: UserId,
) -> Result<bool, ContractError> {
    if viewer == user {
        return Ok(true);
    }
    match section_feature(caps, "profile.levels") {
        Some(feature) => is_allowed(pool, feature, user).await,
        None => Ok(false),
    }
}

/// A profile field holds at most this many characters.
const MAX_VALUE: usize = 23;

pub struct GamblingSection;

fn field(label: &'static str, amount: i64) -> Field {
    let value = amount.format();
    let value = if value.len() > MAX_VALUE { amount.to_string() } else { value };
    Field { label, value }
}

#[async_trait]
impl ProfileSection for GamblingSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let wallet = sqlx::query!(
            r#"SELECT g.coins, g.gems, COALESCE(m.prestige, 0) AS "prestige!"
            FROM gambling g
            LEFT JOIN gambling_mine m ON m.slot = g.slot AND m.user_id = g.user_id
            WHERE g.slot = $1 AND g.user_id = $2"#,
            cx.slot.as_str(),
            as_i64(cx.user.get())
        )
        .fetch_optional(cx.pool)
        .await?;

        Ok(wallet.map(|wallet| {
            let mut fields =
                vec![field("Coins", wallet.coins), field("Gems", wallet.gems)];
            if wallet.prestige != 0 {
                fields.push(field("Prestige", wallet.prestige));
            }
            Section { fields, ..Section::default() }
        }))
    }
}
