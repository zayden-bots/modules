use serenity::all::{Colour, CreateEmbed, EmojiId};
use zayden_core::FormatNum;

use super::Advance;
use super::manager::{GOAL_COINS, SET_GEMS};
use crate::{GEM, Result, tomorrow};

/// One embed per message, in the order to post them.
pub(crate) fn embeds(
    advance: &Advance,
    coin: Option<EmojiId>,
) -> Result<Vec<CreateEmbed<'static>>> {
    let coin =
        coin.map_or_else(|| "coins".to_owned(), |coin| format!("<:coin:{coin}>"));

    let mut embeds: Vec<_> = advance
        .completed
        .iter()
        .map(|goal| {
            CreateEmbed::new()
                .description(format!(
                    "**Daily goal completed:** {}\n**Reward:** {} {coin}",
                    goal.title,
                    GOAL_COINS.format()
                ))
                .colour(Colour::DARK_GREEN)
        })
        .collect();

    if advance.all_done {
        embeds.push(
            CreateEmbed::new()
                .description(format!(
                    "You have completed **all** daily goals! 🎉\n**Reward:** {SET_GEMS} {GEM}\n\nGoals reset <t:{}:R>",
                    tomorrow(None)?
                ))
                .colour(Colour::DARK_GREEN),
        );
    }

    Ok(embeds)
}
