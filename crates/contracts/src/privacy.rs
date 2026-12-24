use std::collections::HashSet;

use serenity::all::UserId;
use sqlx::PgPool;
use zayden_app::privacy;
use zayden_core::{Capabilities, as_i64, as_u64};

use crate::{ContractError, ProfileSection};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PrivacyGroup {
    Profile,
    Leaderboards,
    Messages,
    Other,
}

/// Something each person can switch off, or has to switch on, for every server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivacyFeature {
    /// Stored with choices, so it never changes.
    pub key: &'static str,
    pub label: &'static str,
    /// What happens while it is on, in under 100 characters.
    pub description: &'static str,
    pub group: PrivacyGroup,
    pub default: bool,
}

pub static LEADERBOARDS: PrivacyFeature = PrivacyFeature {
    key: "leaderboards",
    label: "My name on leaderboards",
    description: "While off, you keep your place but show as \"Hidden member\".",
    group: PrivacyGroup::Leaderboards,
    default: true,
};

pub static DIRECT_MESSAGES: PrivacyFeature = PrivacyFeature {
    key: "direct_messages",
    label: "Optional direct messages",
    description: "Counting notices, group reminders and voice invites.",
    group: PrivacyGroup::Messages,
    default: true,
};

/// Declares choices that don't belong to a profile section.
pub trait PrivacySource: Send + Sync {
    fn features(&self) -> &'static [&'static PrivacyFeature];
}

/// The choice behind a profile section, by its stored key. Switched-off modules
/// count too, because choices apply in every server.
#[must_use]
pub fn section_feature(
    caps: &Capabilities,
    key: &str,
) -> Option<&'static PrivacyFeature> {
    caps.offered::<dyn ProfileSection>()
        .into_iter()
        .map(|(_, section)| &section.info().feature)
        .find(|feature| feature.key == key)
}

/// Which of `users` have the feature on, by choice or by default.
pub async fn allowed(
    pool: &PgPool,
    feature: &PrivacyFeature,
    users: &[UserId],
) -> Result<HashSet<UserId>, ContractError> {
    if users.is_empty() {
        return Ok(HashSet::new());
    }
    let ids: Vec<_> = users.iter().map(|user| as_i64(user.get())).collect();
    let changed =
        privacy::overridden(pool, feature.key, !feature.default, &ids).await?;
    if feature.default {
        Ok(users
            .iter()
            .copied()
            .filter(|user| !changed.contains(&as_i64(user.get())))
            .collect())
    } else {
        Ok(changed.into_iter().map(|user| UserId::new(as_u64(user))).collect())
    }
}

pub async fn is_allowed(
    pool: &PgPool,
    feature: &PrivacyFeature,
    user: UserId,
) -> Result<bool, ContractError> {
    Ok(allowed(pool, feature, &[user]).await?.contains(&user))
}
