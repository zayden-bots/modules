use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use contracts::privacy::DIRECT_MESSAGES;
use contracts::{PrivacyFeature, PrivacySource, ProfileSection};
use serenity::all::{
    ActionRowComponent,
    Component,
    CreateActionRow,
    CreateComponent,
    CreateSelectMenu,
    CreateSelectMenuKind,
    CreateSelectMenuOption,
    SelectMenuKind,
    UserId,
};
use sqlx::PgPool;
use tracing::error;
use zayden_core::limits::select_menu::OPTIONS;
use zayden_core::{Capabilities, as_i64};

use crate::error::{ProfileError, Result};

pub const MENU_ID: &str = "profile_privacy";

pub const TEXT: &str = "**Your privacy**\nWhat you select is shared or allowed. \
     Everything else stays private. This applies in every server.";

static FEATURES: [&PrivacyFeature; 1] = [&DIRECT_MESSAGES];

pub struct DirectMessages;

impl PrivacySource for DirectMessages {
    fn features(&self) -> &'static [&'static PrivacyFeature] {
        &FEATURES
    }
}

#[must_use]
pub fn is_on<S: BuildHasher>(
    feature: &PrivacyFeature,
    choices: &HashMap<String, bool, S>,
) -> bool {
    choices.get(feature.key).copied().unwrap_or(feature.default)
}

/// Everything a member can choose, in menu order, from switched-off modules too.
#[must_use]
pub fn features(caps: &Capabilities) -> Vec<&'static PrivacyFeature> {
    let sections =
        caps.offered::<dyn ProfileSection>().into_iter().map(|(_, section)| {
            let info = section.info();
            (info.order, &info.feature)
        });
    let others = caps
        .offered::<dyn PrivacySource>()
        .into_iter()
        .flat_map(|(_, source)| source.features())
        .map(|feature| (u8::MAX, *feature));

    let mut found: Vec<_> = sections.chain(others).collect();
    found.sort_by_key(|(order, feature)| (feature.group, *order));
    let mut seen = HashSet::new();
    let mut features: Vec<_> = found
        .into_iter()
        .map(|(_, feature)| feature)
        .filter(|feature| seen.insert(feature.key))
        .collect();

    if features.len() > OPTIONS {
        error!(
            count = features.len(),
            limit = OPTIONS,
            "too many privacy choices for one menu"
        );
        features.truncate(OPTIONS);
    }
    features
}

pub fn menu<S: BuildHasher>(
    features: &[&'static PrivacyFeature],
    choices: &HashMap<String, bool, S>,
) -> CreateComponent<'static> {
    let options: Vec<_> = features
        .iter()
        .map(|feature| {
            CreateSelectMenuOption::new(feature.label, feature.key)
                .description(feature.description)
                .default_selection(is_on(feature, choices))
        })
        .collect();
    let max = u8::try_from(options.len()).unwrap_or(u8::MAX);

    CreateComponent::ActionRow(CreateActionRow::select_menu(
        CreateSelectMenu::new(MENU_ID, CreateSelectMenuKind::String {
            options: options.into(),
        })
        .placeholder("Nothing is shared")
        .min_values(0)
        .max_values(max),
    ))
}

/// What a sent menu showed as on or off, for the features that still exist.
#[must_use]
pub fn shown(
    message: &[Component],
    features: &[&'static PrivacyFeature],
) -> Vec<(&'static PrivacyFeature, bool)> {
    message
        .iter()
        .filter_map(|component| match component {
            Component::ActionRow(row) => Some(&row.components),
            Component::Section(_)
            | Component::TextDisplay(_)
            | Component::MediaGallery(_)
            | Component::File(_)
            | Component::Separator(_)
            | Component::Container(_)
            | Component::Label(_)
            | Component::Unknown(_) => None,
        })
        .flatten()
        .filter_map(|component| match component {
            ActionRowComponent::SelectMenu(menu)
                if menu.custom_id.as_str() == MENU_ID =>
            {
                Some(&menu.kind)
            },
            ActionRowComponent::SelectMenu(_) | ActionRowComponent::Button(_) => {
                None
            },
        })
        .filter_map(|kind| match kind {
            SelectMenuKind::String { options } => Some(options),
            SelectMenuKind::User {}
            | SelectMenuKind::Role {}
            | SelectMenuKind::Mentionable {}
            | SelectMenuKind::Channel { .. } => None,
        })
        .flatten()
        .filter_map(|option| {
            let feature = features
                .iter()
                .find(|feature| feature.key == option.value.as_str())?;
            Some((*feature, option.default))
        })
        .collect()
}

/// What the member changed in the menu they saw. Comparing with the menu rather than
/// the database keeps an old menu from undoing a choice made elsewhere since.
#[must_use]
pub fn changes(
    shown: &[(&'static PrivacyFeature, bool)],
    selected: &[String],
) -> Vec<(&'static str, bool)> {
    shown
        .iter()
        .filter_map(|(feature, was_on)| {
            let on = selected.iter().any(|key| key == feature.key);
            (on != *was_on).then_some((feature.key, on))
        })
        .collect()
}

pub async fn choices(pool: &PgPool, user: UserId) -> Result<HashMap<String, bool>> {
    zayden_app::privacy::choices(pool, as_i64(user.get())).await.map_err(|error| {
        error!(%error, user_id = %user, "failed to read privacy choices");
        ProfileError::Choices(error)
    })
}

pub async fn save(
    pool: &PgPool,
    user: UserId,
    changes: &[(&str, bool)],
) -> Result<()> {
    write(pool, user, changes).await.map_err(|error| {
        error!(%error, user_id = %user, "failed to save privacy choices");
        ProfileError::NotSaved(error)
    })
}

async fn write(
    pool: &PgPool,
    user: UserId,
    changes: &[(&str, bool)],
) -> sqlx::Result<()> {
    if changes.is_empty() {
        return Ok(());
    }
    let mut conn = pool.acquire().await?;
    zayden_app::privacy::set(&mut conn, as_i64(user.get()), changes).await
}
