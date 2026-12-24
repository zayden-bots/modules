use async_trait::async_trait;
use contracts::profile::Badge;
use contracts::{
    BoardPeriod,
    ContractError,
    PrivacyFeature,
    PrivacyGroup,
    ProfileSection,
    Section,
    SectionCx,
    SectionInfo,
};
use serenity::all::Colour;
use zayden_core::{FormatNum, as_i64};

use crate::me::capitalised;

const MAX_SHOWN: i64 = 6;

static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.wins",
        label: "Wins",
        description: "The weekly and monthly leaderboards you won in this server.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 210,
};

/// First places on this server's boards, from `podium_results`.
pub struct WinsSection;

/// `podium_results` keeps no label, so the board's key has to do.
fn label(board: &str, period: BoardPeriod, wins: i64) -> String {
    let board = capitalised(&board.replace(['.', '_'], " "));
    let period = match period {
        BoardPeriod::All => "",
        BoardPeriod::Week => " weekly",
        BoardPeriod::Month => " monthly",
    };
    if wins > 1 {
        format!("{board}{period} ×{}", wins.format())
    } else {
        format!("{board}{period}")
    }
}

#[async_trait]
impl ProfileSection for WinsSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        // Two rules on one board, such as two roles, settle the same win.
        let rows = sqlx::query!(
            r#"SELECT board, period, count(DISTINCT period_start) AS "wins!"
               FROM podium_results
               WHERE guild_id = $1 AND slot = $2 AND user_id = $3 AND place = 1
               GROUP BY board, period
               ORDER BY max(period_start) DESC, board, period
               LIMIT $4"#,
            as_i64(cx.guild.get()),
            cx.slot.as_str(),
            as_i64(cx.user.get()),
            MAX_SHOWN
        )
        .fetch_all(cx.pool)
        .await?;

        let badges: Vec<_> = rows
            .into_iter()
            .filter_map(|row| {
                let period = BoardPeriod::parse(&row.period)?;
                Some(Badge {
                    label: label(&row.board, period, row.wins),
                    colour: Colour::GOLD.0,
                })
            })
            .collect();
        Ok((!badges.is_empty()).then(|| Section { badges, ..Section::default() }))
    }
}
