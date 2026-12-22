use contracts::board::MAX_PAGE;
use contracts::{BoardDef, BoardPeriod, Place, ScopeKind, Unit};
use leaderboard::custom_id::{LbId, LbNav, LbScope};
use serenity::all::{GenericChannelId, GuildId};
use zayden_app::applications::Slot;

const GUILD: GuildId = GuildId::new(7);
const CHANNEL: GenericChannelId = GenericChannelId::new(0xabc);
const SCOPES: [LbScope; 3] =
    [LbScope::Server, LbScope::Channel(CHANNEL), LbScope::Global];
const PERIODS: [BoardPeriod; 3] =
    [BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month];
const NAVS: [LbNav; 3] = [LbNav::Prev, LbNav::Next, LbNav::Me];

static MEMBERS: BoardDef = BoardDef {
    key: "fake.members",
    choice: "members",
    label: "Members",
    emoji: "🏁",
    value_label: "Points",
    prefix: "",
    unit: Unit::None,
    extra: &[],
    scopes: &[ScopeKind::Server, ScopeKind::Channel],
    periods: &[BoardPeriod::All, BoardPeriod::Month],
    note: None,
    empty: "Empty.",
    ranks_users: true,
};

static CHANNELS: BoardDef = BoardDef { ranks_users: false, ..MEMBERS };

const fn id(scope: LbScope, period: BoardPeriod, nav: LbNav) -> LbId<'static> {
    LbId { key: "arcade.pie", scope, period, page: 12, nav }
}

#[test]
fn every_scope_period_and_nav_round_trips() {
    for scope in SCOPES {
        for period in PERIODS {
            for nav in NAVS {
                let id = id(scope, period, nav);
                assert_eq!(LbId::parse(&id.to_string()), Some(id));
            }
        }
    }
}

#[test]
fn ids_have_the_documented_form() {
    let server = id(LbScope::Server, BoardPeriod::All, LbNav::Prev);
    let channel = id(LbScope::Channel(CHANNEL), BoardPeriod::Week, LbNav::Next);
    let global = id(LbScope::Global, BoardPeriod::Month, LbNav::Me);

    assert_eq!(server.to_string(), "lb:1:arcade.pie:s:a:12:p");
    assert_eq!(channel.to_string(), "lb:1:arcade.pie:cabc:w:12:n");
    assert_eq!(global.to_string(), "lb:1:arcade.pie:g:m:12:m");
}

#[test]
fn malformed_ids_are_rejected() {
    let long_key = format!("lb:1:{}:s:a:1:p", "k".repeat(33));
    let above_max = format!("lb:1:k:s:a:{}:p", MAX_PAGE + 1);
    for input in [
        "",
        "lb:",
        "arcade:1:k:s:a:1:p",
        "lb:2:k:s:a:1:p",
        "lb::k:s:a:1:p",
        "lb:1:k:s:a:1",
        "lb:1:k:s:a:1:p:p",
        "lb:1::s:a:1:p",
        "lb:1:Key:s:a:1:p",
        "lb:1:k-k:s:a:1:p",
        "lb:1:é:s:a:1:p",
        long_key.as_str(),
        "lb:1:k:c:a:1:p",
        "lb:1:k:c0:a:1:p",
        "lb:1:k:c0a:a:1:p",
        "lb:1:k:cABC:a:1:p",
        "lb:1:k:c+a:a:1:p",
        "lb:1:k:cxyz:a:1:p",
        "lb:1:k:cffffffffffffffff:a:1:p",
        "lb:1:k:c10000000000000000:a:1:p",
        "lb:1:k:x:a:1:p",
        "lb:1:k:sa:a:1:p",
        "lb:1:k::a:1:p",
        "lb:1:k:s:d:1:p",
        "lb:1:k:s::1:p",
        "lb:1:k:s:a:0:p",
        "lb:1:k:s:a:01:p",
        "lb:1:k:s:a:-1:p",
        "lb:1:k:s:a::p",
        above_max.as_str(),
        "lb:1:k:s:a:1:x",
        "lb:1:k:s:a:1:",
    ] {
        assert_eq!(LbId::parse(input), None, "{input}");
    }
}

#[test]
fn the_longest_id_fits_discords_limit() {
    let key = "k".repeat(32);
    let id = LbId {
        key: &key,
        scope: LbScope::Channel(GenericChannelId::new(u64::MAX - 1)),
        period: BoardPeriod::Month,
        page: MAX_PAGE,
        nav: LbNav::Next,
    };
    let text = id.to_string();

    assert!(text.len() <= 100, "{} characters", text.len());
    assert_eq!(LbId::parse(&text), Some(id));
}

#[test]
fn query_takes_the_guild_from_the_interaction() {
    let id = id(LbScope::Channel(CHANNEL), BoardPeriod::Month, LbNav::Next);
    let query = id.query(Slot::Maria, GUILD, &MEMBERS).unwrap();

    assert_eq!(query.slot, Slot::Maria);
    assert_eq!(query.board, &MEMBERS);
    assert_eq!(query.place, Place::Channel { guild: GUILD, channel: CHANNEL });
    assert_eq!(query.period, BoardPeriod::Month);
    assert_eq!(query.page, 12);
    assert_eq!(LbScope::from(query.place), id.scope);
}

#[test]
fn query_refuses_what_the_board_does_not_support() {
    let query = |scope, period, nav, board| {
        id(scope, period, nav).query(Slot::Zayden, GUILD, board)
    };
    let all = BoardPeriod::All;

    assert_eq!(query(LbScope::Global, all, LbNav::Next, &MEMBERS), None);
    assert_eq!(
        query(LbScope::Server, BoardPeriod::Week, LbNav::Next, &MEMBERS),
        None
    );
    assert_eq!(query(LbScope::Server, all, LbNav::Me, &CHANNELS), None);
    assert!(query(LbScope::Server, all, LbNav::Me, &MEMBERS).is_some());
    assert!(query(LbScope::Server, all, LbNav::Prev, &CHANNELS).is_some());
}
