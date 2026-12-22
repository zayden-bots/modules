use std::iter::once;

use contracts::board::MAX_PAGE;
use contracts::{
    BoardDef,
    BoardPage,
    BoardPeriod,
    BoardQuery,
    Entry,
    Place,
    ScopeKind,
    Subject,
    Unit,
};
use leaderboard::render::{LiveText, live, render};
use serde_json::Value;
use serenity::all::{EmojiId, GenericChannelId, GuildId, UserId};
use zayden_app::applications::Slot;
use zayden_core::EmojiCache;

const GUILD: GuildId = GuildId::new(1);

const BASE: BoardDef = BoardDef {
    key: "fake.points",
    choice: "points",
    label: "Points",
    emoji: "🏁",
    value_label: "Points",
    prefix: "",
    unit: Unit::None,
    extra: &[],
    scopes: &[ScopeKind::Server, ScopeKind::Channel, ScopeKind::Global],
    periods: &[BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month],
    note: Some("Solo runs are not ranked"),
    empty: "No scores yet.",
    ranks_users: true,
};

static PLAIN: BoardDef = BASE;
static TEXT: BoardDef = BoardDef { unit: Unit::Text("pts"), ..BASE };
static EMOJI: BoardDef = BoardDef { unit: Unit::Emoji("💎"), ..BASE };
static APP_EMOJI: BoardDef = BoardDef { unit: Unit::AppEmoji("coin"), ..BASE };
static MISSING_EMOJI: BoardDef = BoardDef { unit: Unit::AppEmoji("gone"), ..BASE };
static LEVELS: BoardDef =
    BoardDef { prefix: "Level ", extra: &["XP", "Messages"], ..BASE };
static CHANNELS: BoardDef = BoardDef { ranks_users: false, note: None, ..BASE };
static RANKS: BoardDef =
    BoardDef { prefix: "Rank ", unit: Unit::Text("pts"), ..BASE };

const fn query(board: &'static BoardDef) -> BoardQuery {
    BoardQuery {
        slot: Slot::Zayden,
        board,
        place: Place::Server(GUILD),
        period: BoardPeriod::All,
        start: None,
        page: 1,
    }
}

fn page(values: &[i64]) -> BoardPage {
    let entries = values
        .iter()
        .map(|value| Entry {
            subject: Subject::User(UserId::new(9)),
            value: *value,
            extra: Vec::new(),
            text: None,
            live: false,
        })
        .collect();
    BoardPage { entries, has_next: true }
}

fn rendered(q: &BoardQuery, page: &BoardPage) -> (Value, Vec<Value>) {
    let labels: Vec<_> = (1..=page.entries.len()).map(|n| format!("u{n}")).collect();
    let emojis: EmojiCache = once(("coin", EmojiId::new(5))).collect();
    let (embed, components) = render(q, page, &labels, &emojis);
    let buttons = serde_json::to_value(components)
        .unwrap_or_default()
        .pointer("/0/components")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    (serde_json::to_value(embed).unwrap_or_default(), buttons)
}

fn text(node: &Value, key: &str) -> String {
    node.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn body(board: &'static BoardDef, page: &BoardPage) -> String {
    text(&rendered(&query(board), page).0, "description")
}

fn disabled(button: &Value) -> bool {
    button.get("disabled").and_then(Value::as_bool) == Some(true)
}

#[test]
fn units_follow_the_value() {
    let page = page(&[12_345]);

    assert_eq!(body(&PLAIN, &page), "🥇 u1 — 12,345");
    assert_eq!(body(&TEXT, &page), "🥇 u1 — 12,345 pts");
    assert_eq!(body(&EMOJI, &page), "🥇 u1 — 12,345 💎");
    assert_eq!(body(&APP_EMOJI, &page), "🥇 u1 — 12,345 <:coin:5>");
}

#[test]
fn a_missing_app_emoji_renders_as_nothing() {
    assert_eq!(body(&MISSING_EMOJI, &page(&[1])), "🥇 u1 — 1");
}

#[test]
fn prefix_extras_and_live_surround_the_value() {
    let mut page = page(&[7]);
    page.entries[0].extra = vec![1_234, 56];
    page.entries[0].live = true;

    assert_eq!(
        body(&LEVELS, &page),
        "🥇 u1 — Level 7 (XP 1,234 · Messages 56) (live)"
    );
}

#[test]
fn medals_give_way_to_numbers() {
    assert_eq!(
        body(&PLAIN, &page(&[4, 3, 2, 1])),
        "🥇 u1 — 4\n🥈 u2 — 3\n🥉 u3 — 2\n#4 u4 — 1"
    );
}

#[test]
fn positions_continue_on_the_second_page() {
    let q = BoardQuery { page: 2, ..query(&PLAIN) };
    let (embed, _) = rendered(&q, &page(&[2, 1]));

    assert_eq!(embed["description"], "#11 u1 — 2\n#12 u2 — 1");
    assert_eq!(embed["footer"]["text"], "Page 2");
}

#[test]
fn titles_name_the_scope_and_a_limited_period() {
    let channel = Place::Channel { guild: GUILD, channel: GenericChannelId::new(2) };
    for (place, period, title) in [
        (Place::Server(GUILD), BoardPeriod::All, "🏁 Points · This server"),
        (channel, BoardPeriod::Week, "🏁 Points · This channel · This week"),
        (Place::Global, BoardPeriod::Month, "🏁 Points · Global · This month"),
    ] {
        let q = BoardQuery { place, period, ..query(&PLAIN) };
        assert_eq!(rendered(&q, &page(&[1])).0["title"], title);
    }
}

#[test]
fn an_empty_board_differs_from_an_empty_page() {
    let first = query(&PLAIN);
    let later = BoardQuery { page: 3, ..first };

    assert_eq!(rendered(&first, &page(&[])).0["description"], "No scores yet.");
    assert_eq!(
        rendered(&later, &page(&[])).0["description"],
        "Nothing on this page."
    );
}

#[test]
fn the_note_shows_only_on_the_global_scope() {
    let footer = |board, place| {
        let q = BoardQuery { place, ..query(board) };
        rendered(&q, &page(&[1])).0["footer"]["text"].clone()
    };

    assert_eq!(footer(&PLAIN, Place::Server(GUILD)), "Page 1");
    assert_eq!(footer(&PLAIN, Place::Global), "Page 1 · Solo runs are not ranked");
    assert_eq!(footer(&CHANNELS, Place::Global), "Page 1");
}

#[test]
fn buttons_carry_the_target_page() {
    let q = BoardQuery { page: 4, ..query(&PLAIN) };
    let ids: Vec<_> = rendered(&q, &page(&[1]))
        .1
        .iter()
        .map(|button| text(button, "custom_id"))
        .collect();

    assert_eq!(ids, [
        "lb:1:fake.points:s:a:3:p",
        "lb:1:fake.points:s:a:4:m",
        "lb:1:fake.points:s:a:5:n",
    ]);
}

#[test]
fn there_is_no_me_button_on_a_board_without_members() {
    let (_, buttons) = rendered(&query(&CHANNELS), &page(&[1]));

    assert_eq!(buttons.len(), 2);
    assert_eq!(buttons[0]["custom_id"], "lb:1:fake.points:s:a:1:p");
    assert_eq!(buttons[1]["custom_id"], "lb:1:fake.points:s:a:2:n");
}

#[test]
fn nav_buttons_stop_at_both_ends() {
    let mut last = page(&[1]);
    last.has_next = false;

    let (_, first) = rendered(&query(&PLAIN), &page(&[1]));
    assert!(disabled(&first[0]) && !disabled(&first[2]));

    let q = BoardQuery { page: 2, ..query(&PLAIN) };
    let (_, end) = rendered(&q, &last);
    assert!(!disabled(&end[0]) && disabled(&end[2]));

    let q = BoardQuery { page: MAX_PAGE, ..query(&PLAIN) };
    let (_, max) = rendered(&q, &page(&[1]));
    assert!(disabled(&max[2]));
}

#[test]
fn an_entrys_text_replaces_prefix_value_and_unit() {
    let mut page = page(&[7]);
    assert_eq!(body(&RANKS, &page), "🥇 u1 — Rank 7 pts");

    page.entries[0].text = Some("Gold".to_owned());

    assert_eq!(body(&RANKS, &page), "🥇 u1 — Gold");
}

fn live_text(q: &BoardQuery, values: &[i64]) -> LiveText {
    let entries = page(values).entries;
    let labels: Vec<_> = (1..=entries.len()).map(|n| format!("u{n}")).collect();
    live(q, &entries, &labels, &EmojiCache::default())
}

fn in_channel(period: BoardPeriod) -> BoardQuery {
    let place = Place::Channel { guild: GUILD, channel: GenericChannelId::new(2) };
    BoardQuery { place, period, ..query(&PLAIN) }
}

#[test]
fn an_unchanged_live_board_gives_the_same_text_again() {
    let q = query(&PLAIN);

    let first = live_text(&q, &[5, 3]);

    assert_eq!(first, live_text(&q, &[5, 3]));
    assert_eq!(first.title, "🏁 Points · This server");
    assert_eq!(first.description, "🥇 u1 — 5\n🥈 u2 — 3");
}

#[test]
fn a_live_channel_board_names_its_channel() {
    let text = live_text(&in_channel(BoardPeriod::Week), &[5]);

    assert_eq!(text.title, "🏁 Points · This week");
    assert_eq!(text.description, "<#2>\n🥇 u1 — 5");
}

#[test]
fn an_empty_live_board_shows_the_boards_empty_text() {
    let server = live_text(&query(&PLAIN), &[]);
    let channel = live_text(&in_channel(BoardPeriod::All), &[]);

    assert_eq!(server.description, "No scores yet.");
    assert_eq!(channel.description, "<#2>\nNo scores yet.");
}
