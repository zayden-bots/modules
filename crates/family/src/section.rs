use async_trait::async_trait;
use contracts::privacy::allowed;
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
use zayden_core::as_i64;

use crate::FamilyError;

pub static SECTION: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.family",
        label: "Family",
        description: "Your partners, children and parents in this server.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 70,
};

/// Fails for the first of `users` who doesn't share their family. Your own is always
/// yours to see.
pub async fn ensure_shared(
    pool: &PgPool,
    viewer: UserId,
    users: &[UserId],
) -> Result<(), FamilyError> {
    let others: Vec<_> =
        users.iter().copied().filter(|user| *user != viewer).collect();
    let shared = allowed(pool, &SECTION.feature, &others).await?;
    let private = others.into_iter().find(|user| !shared.contains(user));
    private.map_or(Ok(()), |user| Err(FamilyError::Private(user)))
}

pub struct FamilySection;

#[async_trait]
impl ProfileSection for FamilySection {
    fn info(&self) -> &'static SectionInfo {
        &SECTION
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let counts = sqlx::query!(
            r#"SELECT
                (SELECT count(*) FROM family_partners
                    WHERE guild_id = $1 AND (user_id = $2 OR partner_id = $2)
                ) AS "partners!",
                (SELECT count(*) FROM family_parent_child
                    WHERE guild_id = $1 AND parent_id = $2
                ) AS "children!",
                (SELECT count(*) FROM family_parent_child
                    WHERE guild_id = $1 AND child_id = $2
                ) AS "parents!""#,
            as_i64(cx.guild.get()),
            as_i64(cx.user.get()),
        )
        .fetch_one(cx.pool)
        .await?;

        let fields: Vec<Field> = [
            ("Partners", counts.partners),
            ("Children", counts.children),
            ("Parents", counts.parents),
        ]
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(label, count)| Field { label, value: count.to_string() })
        .collect();

        Ok((!fields.is_empty()).then(|| Section { fields, ..Section::default() }))
    }
}
