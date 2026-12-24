use std::sync::Arc;

use contracts::{ProfileSection, Section, SectionCx, SectionInfo};
use futures::future::join_all;
use serenity::all::UserId;
use tracing::error;

use crate::error::{ProfileError, Result};
use crate::privacy::{choices, is_on};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// What others see: only what the member shares.
    Public,
    /// Everything, for the member alone.
    Own,
}

impl View {
    pub fn choose(viewer: UserId, target: UserId, private: bool) -> Result<Self> {
        match (private, viewer == target) {
            (false, _) => Ok(Self::Public),
            (true, true) => Ok(Self::Own),
            (true, false) => Err(ProfileError::NotYours),
        }
    }
}

/// Loads a member's sections in card order. Hidden ones are never loaded for the
/// public view, and nothing is when the member's choices can't be read.
pub async fn collect(
    cx: &SectionCx<'_>,
    sections: &[Arc<dyn ProfileSection>],
    view: View,
) -> Result<Vec<(&'static SectionInfo, Section)>> {
    let choices = match view {
        View::Own => None,
        View::Public => Some(choices(cx.pool, cx.user).await?),
    };

    let visible = sections.iter().filter(|section| {
        choices
            .as_ref()
            .is_none_or(|choices| is_on(&section.info().feature, choices))
    });
    let mut loaded: Vec<_> =
        join_all(visible.map(|section| load(cx, section.as_ref())))
            .await
            .into_iter()
            .flatten()
            .collect();
    loaded.sort_by_key(|(info, _)| info.order);
    Ok(loaded)
}

async fn load(
    cx: &SectionCx<'_>,
    section: &dyn ProfileSection,
) -> Option<(&'static SectionInfo, Section)> {
    let info = section.info();
    match section.section(cx).await {
        Ok(content) => content
            .filter(|content| !content.is_empty())
            .map(|content| (info, content)),
        Err(error) => {
            error!(
                %error,
                section = info.feature.key,
                guild_id = %cx.guild,
                user_id = %cx.user,
                "profile section failed"
            );
            None
        },
    }
}
