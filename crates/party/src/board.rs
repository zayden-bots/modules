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

pub(crate) const TRIVIA_STAT: StatDef = StatDef::counter("party.trivia");

static STATS: [StatInfo; 1] = [StatInfo {
    key: TRIVIA_STAT.key,
    label: "Trivia",
    prefix: "",
    suffix: " correct trivia answers",
    flag: false,
}];

static GROUP: BoardGroup = BoardGroup {
    name: "trivia",
    description: "Who knows the most.",
    option: "board",
};

const TRIVIA: BoardDef = BoardDef {
    key: "party.trivia",
    choice: "trivia",
    label: "Trivia",
    emoji: "🧠",
    value_label: "Correct answers",
    prefix: "",
    unit: Unit::Text("pts"),
    extra: &[],
    scopes: &[ScopeKind::Server],
    periods: &[BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month],
    note: None,
    empty: "No points yet.",
    ranks_users: true,
};

static BOARDS: [BoardDef; 1] = [TRIVIA];

pub static PARTY_STATS: LedgerStats = LedgerStats(&STATS);

pub static PARTY_BOARDS: LedgerBoards = LedgerBoards {
    group: &GROUP,
    boards: &BOARDS,
    stats: &[BoardStats { value: &[TRIVIA_STAT], extra: &[] }],
};
