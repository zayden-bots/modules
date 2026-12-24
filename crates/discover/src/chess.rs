use std::fmt;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::Deserialize;
use serenity::all::{
    ButtonStyle,
    Colour,
    CreateButton,
    CreateComponent,
    CreateEmbed,
    CreateEmbedFooter,
    CreateInputText,
    CreateLabel,
    CreateModal,
    CreateModalComponent,
    CreateTextDisplay,
    InputTextStyle,
};
use zayden_core::{button, button_row};

use crate::custom_id;
use crate::error::FetchError;
use crate::fen::{self, Position, UciMove};
use crate::settings::DiscoverSettings;
use crate::solve::Line;

pub const DAILY_URL: &str = "https://lichess.org/api/puzzle/daily";
pub const MAX_BODY: usize = 64 * 1024;
pub const MAX_SOLUTION: usize = 30;
pub const MAX_THEMES: usize = 10;
pub const PNG_NAME: &str = "chess-daily.png";
pub const SPOILED: &str =
    "You've seen the solution, so solving this puzzle won't earn you points.";
pub const MOVES_FIELD: &str = "moves";

const MAX_INPUT: u16 = 300;
const EMBED_COLOUR: Colour = Colour::new(0x0076_9656);
const MAX_ID_LEN: usize = 16;
const MAX_THEME_LEN: usize = 40;

#[derive(Clone, PartialEq, Eq)]
pub struct DailyPuzzle {
    pub id: String,
    pub rating: u16,
    pub plays: u64,
    pub themes: Vec<String>,
    pub position: Position,
    pub solution: Vec<UciMove>,
    pub line: Line,
    pub last_move: Option<UciMove>,
}

/// Only the id, so that no log line can hold the solution.
impl fmt::Debug for DailyPuzzle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DailyPuzzle").field("id", &self.id).finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct DailyResponse {
    puzzle: RawPuzzle,
}

#[derive(Deserialize)]
struct RawPuzzle {
    id: String,
    rating: i64,
    plays: u64,
    solution: Vec<String>,
    themes: Vec<String>,
    fen: String,
    #[serde(rename = "lastMove")]
    last_move: Option<String>,
}

#[must_use]
pub fn valid_id(id: &str) -> bool {
    (1..=MAX_ID_LEN).contains(&id.len())
        && id.chars().all(|c| c.is_ascii_alphanumeric())
}

#[must_use]
pub fn theme_label(raw: &str) -> Option<String> {
    if raw.is_empty()
        || raw.len() > MAX_THEME_LEN
        || !raw.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    let mut out = String::with_capacity(raw.len() + 4);
    let mut previous: Option<char> = None;
    for c in raw.chars() {
        let needs_space = previous.is_some_and(|prev| {
            c.is_ascii_uppercase()
                || (c.is_ascii_digit() && prev.is_ascii_lowercase())
        });
        if needs_space {
            out.push(' ');
        }
        out.push(c.to_ascii_lowercase());
        previous = Some(c);
    }
    let mut chars = out.chars();
    let first = chars.next()?;
    Some(format!("{}{}", first.to_ascii_uppercase(), chars.as_str()))
}

pub fn parse_daily(body: &[u8]) -> Result<DailyPuzzle, FetchError> {
    let raw = serde_json::from_slice::<DailyResponse>(body)?.puzzle;
    if !valid_id(&raw.id) {
        return Err(FetchError::Shape("invalid puzzle id"));
    }
    let rating = u16::try_from(raw.rating)
        .ok()
        .filter(|rating| (1..=4000).contains(rating))
        .ok_or(FetchError::Shape("rating out of range"))?;
    if raw.solution.is_empty() || raw.solution.len() > MAX_SOLUTION {
        return Err(FetchError::Shape("solution length"));
    }
    let solution = raw
        .solution
        .iter()
        .map(|mv| UciMove::parse(mv))
        .collect::<Option<Vec<_>>>()
        .ok_or(FetchError::Shape("unparsable solution move"))?;
    let position =
        fen::parse(&raw.fen).map_err(|_e| FetchError::Shape("invalid fen"))?;
    let first = solution.first().ok_or(FetchError::Shape("solution length"))?;
    if position.board.get(first.from).is_none_or(|p| p.color != position.turn) {
        return Err(FetchError::Shape("solution does not match side to move"));
    }
    let line = Line::new(&raw.fen, &solution)
        .ok_or(FetchError::Shape("solution is not playable"))?;
    let themes = raw
        .themes
        .iter()
        .filter_map(|theme| theme_label(theme))
        .take(MAX_THEMES)
        .collect();
    let last_move = raw.last_move.as_deref().and_then(UciMove::parse);
    Ok(DailyPuzzle {
        id: raw.id,
        rating,
        plays: raw.plays,
        themes,
        position,
        solution,
        line,
        last_move,
    })
}

#[must_use]
pub fn solution_text(puzzle: &DailyPuzzle) -> String {
    let moves = puzzle
        .solution
        .iter()
        .enumerate()
        .map(
            |(index, mv)| {
                if index % 2 == 0 { format!("**{mv}**") } else { mv.to_string() }
            },
        )
        .collect::<Vec<_>>()
        .join(" ");
    format!("Solution (UCI, your moves in bold): ||{moves}||")
}

#[must_use]
pub fn puzzle_url(id: &str) -> String {
    format!("https://lichess.org/training/{id}")
}

#[must_use]
pub fn today(now: Timestamp) -> Date {
    TimeZone::UTC.to_datetime(now).date()
}

#[must_use]
pub fn is_due(settings: &DiscoverSettings, now: Timestamp) -> bool {
    settings.chess_channel_id.is_some_and(|id| id > 0)
        && (0..=23).contains(&settings.chess_hour_utc)
        && i16::from(TimeZone::UTC.to_datetime(now).hour())
            >= settings.chess_hour_utc
        && settings.chess_last_posted.is_none_or(|d| d < today(now))
}

pub fn embed(puzzle: &DailyPuzzle) -> CreateEmbed<'static> {
    let themes = if puzzle.themes.is_empty() {
        "—".to_owned()
    } else {
        puzzle.themes.join(", ")
    };
    CreateEmbed::new()
        .title("Daily chess puzzle")
        .url(puzzle_url(&puzzle.id))
        .description(format!(
            "**{} to move.** Find the best move.\nRated {} · played {} times",
            puzzle.position.turn.name(),
            puzzle.rating,
            puzzle.plays
        ))
        .field("Themes", themes, false)
        .attachment(PNG_NAME)
        .footer(CreateEmbedFooter::new("Puzzle from lichess.org (CC0)"))
        .colour(EMBED_COLOUR)
}

#[must_use]
pub fn components(puzzle: &DailyPuzzle) -> Vec<CreateComponent<'static>> {
    vec![button_row(vec![
        button(custom_id::solve(&puzzle.id), "Solve", ButtonStyle::Primary),
        button(
            custom_id::solution(&puzzle.id),
            "Show solution",
            ButtonStyle::Secondary,
        ),
        CreateButton::new_link(puzzle_url(&puzzle.id)).label("Solve on Lichess"),
    ])]
}

/// The same for every puzzle, so it says nothing about how many moves are needed.
pub fn solve_form(id: &str, solution_seen: bool) -> CreateModal<'static> {
    let mut components = Vec::new();
    if solution_seen {
        components.push(CreateModalComponent::TextDisplay(CreateTextDisplay::new(
            SPOILED,
        )));
    }
    components.push(CreateModalComponent::Label(
        CreateLabel::input_text(
            "Your answer",
            CreateInputText::new(InputTextStyle::Short, MOVES_FIELD)
                .placeholder("Like Nf3 or g1f3")
                .max_length(MAX_INPUT),
        )
        .description(
            "Only your side's moves, all the way to the end, with spaces between.",
        ),
    ));
    CreateModal::new(custom_id::solve(id), "Solve the puzzle").components(components)
}
