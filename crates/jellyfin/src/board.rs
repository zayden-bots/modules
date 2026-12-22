use contracts::{
    BoardDef,
    BoardGroup,
    BoardPeriod,
    BoardStats,
    LedgerBoards,
    LedgerStats,
    ScopeKind,
    StatDef,
    StatInfo,
    Unit,
};

use crate::games::{GUESS, TRIVIA};

const ALL: &str = "all";

const GUESS_POINTS: StatDef = StatDef::counter("jellyfin.guess");
const GUESS_CORRECT: StatDef = StatDef::counter("jellyfin.guess.correct");
const GUESS_PLAYED: StatDef = StatDef::counter("jellyfin.guess.played");
const TRIVIA_POINTS: StatDef = StatDef::counter("jellyfin.trivia");
const TRIVIA_CORRECT: StatDef = StatDef::counter("jellyfin.trivia.correct");
const TRIVIA_PLAYED: StatDef = StatDef::counter("jellyfin.trivia.played");

/// The stats one settled answer adds to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GameStats {
    pub(crate) points: StatDef,
    pub(crate) correct: StatDef,
    pub(crate) played: StatDef,
}

static STATS: [StatInfo; 2] = [
    StatInfo {
        key: GUESS_POINTS.key,
        label: "Guess the title",
        prefix: "",
        suffix: " points in Guess the title",
    },
    StatInfo {
        key: TRIVIA_POINTS.key,
        label: "Watch trivia",
        prefix: "",
        suffix: " points in Watch trivia",
    },
];

static GROUP: BoardGroup = BoardGroup {
    name: "jellyfin",
    description: "Movie and show game scores.",
    option: "game",
};

static BOARDS: [BoardDef; 3] = [
    board("jellyfin.all", ALL, "All games", "🎬"),
    board("jellyfin.guess", GUESS, "Guess the title", "🖼️"),
    board("jellyfin.trivia", TRIVIA, "Watch trivia", "🍿"),
];

static BOARD_STATS: [BoardStats; 3] = [
    BoardStats {
        value: &[GUESS_POINTS, TRIVIA_POINTS],
        extra: &[&[GUESS_CORRECT, TRIVIA_CORRECT], &[GUESS_PLAYED, TRIVIA_PLAYED]],
    },
    BoardStats {
        value: &[GUESS_POINTS],
        extra: &[&[GUESS_CORRECT], &[GUESS_PLAYED]],
    },
    BoardStats {
        value: &[TRIVIA_POINTS],
        extra: &[&[TRIVIA_CORRECT], &[TRIVIA_PLAYED]],
    },
];

pub static JELLYFIN_STATS: LedgerStats = LedgerStats(&STATS);

pub static JELLYFIN_BOARDS: LedgerBoards =
    LedgerBoards { group: &GROUP, boards: &BOARDS, stats: &BOARD_STATS };

const fn board(
    key: &'static str,
    choice: &'static str,
    label: &'static str,
    emoji: &'static str,
) -> BoardDef {
    BoardDef {
        key,
        choice,
        label,
        emoji,
        value_label: "Points",
        prefix: "",
        unit: Unit::Text("pts"),
        extra: &["Correct", "Played"],
        scopes: &[ScopeKind::Server],
        periods: &[BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month],
        note: None,
        empty: "No scores yet.",
        ranks_users: true,
    }
}

pub(crate) fn game_stats(game: &str) -> Option<GameStats> {
    match game {
        GUESS => Some(GameStats {
            points: GUESS_POINTS,
            correct: GUESS_CORRECT,
            played: GUESS_PLAYED,
        }),
        TRIVIA => Some(GameStats {
            points: TRIVIA_POINTS,
            correct: TRIVIA_CORRECT,
            played: TRIVIA_PLAYED,
        }),
        _ => None,
    }
}
