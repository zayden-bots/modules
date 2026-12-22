use contracts::{BoardDef, BoardPeriod, ScopeKind, Unit};

pub(crate) const BASE: BoardDef = BoardDef {
    key: "fake.points",
    choice: "points",
    label: "Points",
    emoji: "🏁",
    value_label: "Points",
    prefix: "",
    unit: Unit::Text("pts"),
    extra: &[],
    scopes: &[ScopeKind::Server, ScopeKind::Channel],
    periods: &[BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month],
    note: None,
    empty: "No scores yet.",
    ranks_users: true,
};

pub(crate) static MEMBERS: BoardDef = BASE;
