use serenity::all::{
    ButtonStyle,
    Colour,
    CreateComponent,
    CreateEmbed,
    CreateEmbedFooter,
};
use zayden_core::{button, button_row};

use crate::custom_id::{ArcadeId, LbNav};
use crate::game::Game;
use crate::scores::{MAX_PAGE, PAGE_SIZE, Page, ScoreRow};

#[must_use]
pub fn line(position: u64, row: &ScoreRow) -> String {
    let place = match position {
        1 => "🥇".to_owned(),
        2 => "🥈".to_owned(),
        3 => "🥉".to_owned(),
        n => format!("#{n}"),
    };
    format!("{place} <@{}> — {} pts (best {})", row.user_id, row.score, row.best)
}

pub fn render(
    game: Game,
    global: bool,
    page_no: u32,
    page: &Page,
) -> (CreateEmbed<'static>, Vec<CreateComponent<'static>>) {
    let scope = if global { "Global" } else { "This server" };
    let first = u64::from(page_no.saturating_sub(1)) * PAGE_SIZE.unsigned_abs();
    let lines = page
        .rows
        .iter()
        .zip(first + 1..)
        .map(|(row, position)| line(position, row))
        .collect::<Vec<_>>()
        .join("\n");
    let description =
        if lines.is_empty() { "No scores yet.".to_owned() } else { lines };

    let embed = CreateEmbed::new()
        .title(format!("🏁 {} · {scope}", game.label()))
        .description(description)
        .footer(CreateEmbedFooter::new(format!("Page {page_no}")))
        .colour(Colour::TEAL);

    let id = |page, nav| ArcadeId::Leaderboard { game, global, page, nav };
    let prev = id(page_no.saturating_sub(1).max(1), LbNav::Prev);
    let next = id(page_no.saturating_add(1).min(MAX_PAGE), LbNav::Next);
    let buttons = vec![
        button(prev, "◀", ButtonStyle::Secondary).disabled(page_no <= 1),
        button(id(page_no, LbNav::Me), "🎯", ButtonStyle::Primary),
        button(next, "▶", ButtonStyle::Secondary).disabled(!page.has_next),
    ];
    (embed, vec![button_row(buttons)])
}
