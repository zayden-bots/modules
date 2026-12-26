use serenity::all::{Colour, CreateEmbed};
use zayden_core::FormatNum;

pub fn create_embed<'a>(
    seq: &str,
    payout: i64,
    bet: i64,
    score: i64,
) -> CreateEmbed<'a> {
    let payout_str = payout.format();

    let desc = format!(
        "# {seq}\n\nCurrent Payout: {payout_str}\n\nBet: {} | Streak: {}\n\nGuess the next number!",
        bet.format(),
        score.format()
    );

    CreateEmbed::new()
        .title("Higher or Lower")
        .description(desc)
        .colour(Colour::TEAL)
}
