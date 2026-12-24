use std::cmp::Reverse;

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
use zayden_app::stats;
use zayden_core::{FormatNum, as_i64};

use crate::board::game_stats;
use crate::game::Game;

pub static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.arcade",
        label: "Arcade",
        description: "Your arcade points in this server.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 40,
};

pub struct ArcadeSection;

#[async_trait]
impl ProfileSection for ArcadeSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let guild = as_i64(cx.guild.get());
        let user = as_i64(cx.user.get());
        let mut conn = cx.pool.acquire().await?;
        let mut totals = Vec::with_capacity(Game::ALL.len());
        for game in Game::ALL {
            let (total, _) = game_stats(game);
            let points =
                stats::total(&mut conn, cx.slot, guild, total.key, user).await?;
            if points > 0 {
                totals.push((game, points));
            }
        }
        totals.sort_by_key(|&(_, points)| Reverse(points));

        let fields: Vec<_> = totals
            .into_iter()
            .map(|(game, points)| Field {
                label: game.label(),
                value: format!("{} pts", points.format()),
            })
            .collect();
        Ok((!fields.is_empty()).then(|| Section { fields, ..Section::default() }))
    }
}
