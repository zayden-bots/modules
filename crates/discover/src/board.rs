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

pub(crate) const CHESS: StatDef = StatDef::counter("discover.chess");

static STATS: [StatInfo; 1] = [StatInfo {
    key: CHESS.key,
    label: "Daily chess",
    prefix: "",
    suffix: " points in daily chess",
    flag: false,
}];

static GROUP: BoardGroup =
    BoardGroup { name: "chess", description: "Daily chess.", option: "board" };

static BOARDS: [BoardDef; 1] = [BoardDef {
    key: CHESS.key,
    choice: "daily",
    label: "Daily chess",
    emoji: "♟️",
    value_label: "Points",
    prefix: "",
    unit: Unit::Text("pts"),
    extra: &[],
    scopes: &[ScopeKind::Server, ScopeKind::Global],
    periods: &[BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month],
    note: None,
    empty: "Nobody has solved a daily puzzle yet.",
    ranks_users: true,
}];

static BOARD_STATS: [BoardStats; 1] = [BoardStats { value: &[CHESS], extra: &[] }];

pub static CHESS_STATS: LedgerStats = LedgerStats(&STATS);

pub static CHESS_BOARDS: LedgerBoards =
    LedgerBoards { group: &GROUP, boards: &BOARDS, stats: &BOARD_STATS };
