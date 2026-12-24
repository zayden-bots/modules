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

use crate::game::Game;

const PIE: StatDef = StatDef::counter("arcade.pie");
const HANGMAN: StatDef = StatDef::counter("arcade.hangman");
const SCRAMBLE: StatDef = StatDef::counter("arcade.scramble");
const PIE_BEST: StatDef = StatDef::max("arcade.pie.best");
const HANGMAN_BEST: StatDef = StatDef::max("arcade.hangman.best");
const SCRAMBLE_BEST: StatDef = StatDef::max("arcade.scramble.best");

static STATS: [StatInfo; 3] = [
    stat(PIE, Game::Pie, " points in Pie Catch"),
    stat(HANGMAN, Game::Hangman, " points in Hangman"),
    stat(SCRAMBLE, Game::Scramble, " points in Word Scramble"),
];

static GROUP: BoardGroup =
    BoardGroup { name: "arcade", description: "Arcade scores.", option: "game" };

static BOARDS: [BoardDef; 3] = [
    board("arcade.pie", Game::Pie, "🥧"),
    board("arcade.hangman", Game::Hangman, "🪢"),
    board("arcade.scramble", Game::Scramble, "🔤"),
];

static BOARD_STATS: [BoardStats; 3] = [
    BoardStats { value: &[PIE], extra: &[&[PIE_BEST]] },
    BoardStats { value: &[HANGMAN], extra: &[&[HANGMAN_BEST]] },
    BoardStats { value: &[SCRAMBLE], extra: &[&[SCRAMBLE_BEST]] },
];

pub static ARCADE_STATS: LedgerStats = LedgerStats(&STATS);

pub static ARCADE_BOARDS: LedgerBoards =
    LedgerBoards { group: &GROUP, boards: &BOARDS, stats: &BOARD_STATS };

const fn stat(def: StatDef, game: Game, suffix: &'static str) -> StatInfo {
    StatInfo { key: def.key, label: game.label(), prefix: "", suffix, flag: false }
}

const fn board(key: &'static str, game: Game, emoji: &'static str) -> BoardDef {
    BoardDef {
        key,
        choice: game.as_str(),
        label: game.label(),
        emoji,
        value_label: "Points",
        prefix: "",
        unit: Unit::Text("pts"),
        extra: &["Best"],
        scopes: &[ScopeKind::Server, ScopeKind::Global],
        periods: &[BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month],
        note: None,
        empty: "No scores yet.",
        ranks_users: true,
    }
}

/// The total of a game's points, and its best single award.
pub(crate) const fn game_stats(game: Game) -> (StatDef, StatDef) {
    match game {
        Game::Pie => (PIE, PIE_BEST),
        Game::Hangman => (HANGMAN, HANGMAN_BEST),
        Game::Scramble => (SCRAMBLE, SCRAMBLE_BEST),
    }
}
