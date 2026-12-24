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

use crate::games::GUESS;

const ALL: &str = "all";

const GUESS_POINTS: StatDef = StatDef::counter("jellyfin.guess");
const GUESS_CORRECT: StatDef = StatDef::counter("jellyfin.guess.correct");
const GUESS_PLAYED: StatDef = StatDef::counter("jellyfin.guess.played");

/// The stats one settled answer adds to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GameStats {
    pub(crate) points: StatDef,
    pub(crate) correct: StatDef,
    pub(crate) played: StatDef,
}

static STATS: [StatInfo; 1] = [StatInfo {
    key: GUESS_POINTS.key,
    label: "Guess the title",
    prefix: "",
    suffix: " points in Guess the title",
    flag: false,
}];

static GROUP: BoardGroup = BoardGroup {
    name: "jellyfin",
    description: "Movie and show game scores.",
    option: "game",
};

static BOARDS: [BoardDef; 2] = [
    board("jellyfin.all", ALL, "All games", "🎬"),
    board("jellyfin.guess", GUESS, "Guess the title", "🖼️"),
];

const GUESS_BOARD: BoardStats = BoardStats {
    value: &[GUESS_POINTS],
    extra: &[&[GUESS_CORRECT], &[GUESS_PLAYED]],
};

static BOARD_STATS: [BoardStats; 2] = [GUESS_BOARD, GUESS_BOARD];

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
        _ => None,
    }
}
