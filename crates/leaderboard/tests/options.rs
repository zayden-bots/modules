use contracts::{BoardDef, BoardGroup, BoardPeriod, ScopeKind, Unit};
use leaderboard::options::{definition, parse};
use serde_json::{Value, json};
use serenity::all::{CommandData, UserId};
use zayden_core::ctx::strip_levels;

const BASE: BoardDef = BoardDef {
    key: "fake.base",
    choice: "base",
    label: "Base",
    emoji: "🏁",
    value_label: "Points",
    prefix: "",
    unit: Unit::None,
    extra: &[],
    scopes: &[ScopeKind::Server],
    periods: &[BoardPeriod::All],
    note: None,
    empty: "Empty.",
    ranks_users: true,
};

static GAME: BoardGroup =
    BoardGroup { name: "fake", description: "Fake scores.", option: "game" };
static BOARD: BoardGroup = BoardGroup { option: "board", ..GAME };

static ONE: [BoardDef; 1] = [BASE];
static MANY: [BoardDef; 2] = [
    BoardDef {
        key: "fake.coins",
        choice: "coins",
        label: "Coins",
        scopes: &[ScopeKind::Global, ScopeKind::Server],
        ..BASE
    },
    BoardDef {
        key: "fake.weekly",
        choice: "weekly",
        label: "Weekly",
        periods: &[BoardPeriod::Week, BoardPeriod::All],
        ..BASE
    },
];
static CHANNELS: [BoardDef; 1] = [BoardDef {
    key: "fake.channels",
    choice: "channels",
    label: "Channels",
    scopes: &[ScopeKind::Server, ScopeKind::Channel, ScopeKind::Global],
    periods: &[BoardPeriod::All, BoardPeriod::Month],
    ranks_users: false,
    ..BASE
}];

type View = (&'static str, ScopeKind, BoardPeriod, Option<UserId>);

fn defined(group: &BoardGroup, boards: &[BoardDef]) -> Value {
    serde_json::to_value(definition(group, boards)).unwrap_or_default()
}

fn list<'a>(node: &'a Value, key: &str) -> &'a [Value] {
    node.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn text<'a>(node: &'a Value, key: &str) -> &'a str {
    node.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn names(command: &Value) -> Vec<&str> {
    list(command, "options").iter().map(|option| text(option, "name")).collect()
}

fn choices(option: &Value) -> Vec<(&str, &str)> {
    list(option, "choices")
        .iter()
        .map(|choice| (text(choice, "name"), text(choice, "value")))
        .collect()
}

fn data(chosen: &[(&str, &str)]) -> serde_json::Result<CommandData> {
    let options: Vec<_> = chosen
        .iter()
        .map(|(name, value)| {
            let kind = if *name == "user" { 6 } else { 3 };
            json!({ "name": name, "type": kind, "value": value })
        })
        .collect();
    serde_json::from_value(json!({
        "id": "1",
        "name": "top",
        "type": 1,
        "resolved": { "users": { "42": {
            "id": "42",
            "username": "ada",
            "discriminator": "0",
            "avatar": null,
        } } },
        "options": [{ "name": "fake", "type": 1, "options": options }],
    }))
}

fn view(
    boards: &'static [BoardDef],
    chosen: &[(&str, &str)],
) -> Result<View, String> {
    let data = data(chosen).map_err(|e| e.to_string())?;
    let selection = parse(&BOARD, boards, strip_levels(data.options(), 1))
        .map_err(|e| e.to_string())?;
    Ok((
        selection.board.choice,
        selection.scope,
        selection.period,
        selection.user.map(|user| user.id),
    ))
}

fn error(boards: &'static [BoardDef], chosen: &[(&str, &str)]) -> String {
    view(boards, chosen).err().unwrap_or_default()
}

#[test]
fn a_single_board_only_offers_the_member_option() {
    let command = defined(&GAME, &ONE);

    assert_eq!(command["type"], 1);
    assert_eq!(command["name"], "fake");
    assert_eq!(command["description"], "Fake scores.");
    assert_eq!(names(&command), ["user"]);
    assert_eq!(command["options"][0]["type"], 6);
    assert_eq!(
        command["options"][0]["description"],
        "Open the page this member is on"
    );
}

#[test]
fn several_boards_offer_the_union_of_their_choices() {
    let command = defined(&BOARD, &MANY);
    let options = &command["options"];

    assert_eq!(names(&command), ["board", "scope", "period", "user"]);
    assert_eq!(options[0]["description"], "Which board");
    assert_eq!(choices(&options[0]), [("Coins", "coins"), ("Weekly", "weekly")]);
    assert_eq!(options[1]["description"], "Whose scores to show");
    assert_eq!(choices(&options[1]), [
        ("This server", "server"),
        ("Global", "global")
    ]);
    assert_eq!(options[2]["description"], "How far back to look");
    assert_eq!(choices(&options[2]), [("All time", "all"), ("This week", "week")]);
    for option in options.as_array().unwrap() {
        assert_ne!(option["required"], true);
    }
}

#[test]
fn the_board_option_of_a_game_group_asks_for_a_game() {
    let command = defined(&GAME, &MANY);

    assert_eq!(command["options"][0]["name"], "game");
    assert_eq!(command["options"][0]["description"], "Which game");
}

#[test]
fn a_channel_board_offers_no_member_option() {
    let command = defined(&BOARD, &CHANNELS);

    assert_eq!(names(&command), ["scope", "period"]);
    assert_eq!(choices(&command["options"][0]), [
        ("This server", "server"),
        ("This channel", "channel"),
        ("Global", "global"),
    ]);
    assert_eq!(choices(&command["options"][1]), [
        ("All time", "all"),
        ("This month", "month")
    ]);
}

#[test]
fn missing_options_use_the_boards_own_defaults() {
    assert_eq!(
        view(&MANY, &[]),
        Ok(("coins", ScopeKind::Global, BoardPeriod::All, None))
    );
    assert_eq!(
        view(&MANY, &[("board", "weekly")]),
        Ok(("weekly", ScopeKind::Server, BoardPeriod::Week, None))
    );
}

#[test]
fn chosen_options_are_used() {
    assert_eq!(
        view(&MANY, &[("scope", "server"), ("user", "42")]),
        Ok(("coins", ScopeKind::Server, BoardPeriod::All, Some(UserId::new(42))))
    );
    assert_eq!(
        view(&CHANNELS, &[("scope", "channel"), ("period", "month")]),
        Ok(("channels", ScopeKind::Channel, BoardPeriod::Month, None))
    );
}

#[test]
fn an_unsupported_scope_names_the_supported_ones() {
    assert_eq!(
        error(&MANY, &[("scope", "channel")]),
        "Coins can only be shown for: Global, This server."
    );
    assert_eq!(
        error(&MANY, &[("board", "weekly"), ("scope", "global")]),
        "Weekly can only be shown for: This server."
    );
}

#[test]
fn an_unsupported_period_names_the_supported_ones() {
    assert_eq!(
        error(&MANY, &[("period", "week")]),
        "Coins can only be shown for: All time."
    );
    assert_eq!(
        error(&MANY, &[("board", "weekly"), ("period", "month")]),
        "Weekly can only be shown for: This week, All time."
    );
}

#[test]
fn a_member_on_a_channel_board_is_refused() {
    assert_eq!(
        error(&CHANNELS, &[("user", "42")]),
        "Channels doesn't rank members."
    );
}

#[test]
fn unknown_choices_are_out_of_date() {
    for option in [("board", "gone"), ("scope", "moon"), ("period", "decade")] {
        assert_eq!(
            error(&MANY, &[option]),
            "This leaderboard is out of date. Use /top."
        );
    }
}
