use std::collections::BTreeMap;

use marketplace::panel::message;
use marketplace::setup::{
    Found,
    LOG_NEEDED,
    NEEDED,
    Ping,
    match_tags,
    problems,
    role_permissions,
    tag_uses,
};
use marketplace::{ids, wait_until};
use serenity::all::{
    GuildId,
    PermissionOverwrite,
    PermissionOverwriteType,
    Permissions,
    RoleId,
};
use zayden_core::RoleRefusal;

const GUILD: GuildId = GuildId::new(1);
const TRADER: RoleId = RoleId::new(2);
const VIEW: Permissions = Permissions::VIEW_CHANNEL;
const REPLY: Permissions = Permissions::SEND_MESSAGES_IN_THREADS;
const POST: Permissions = Permissions::SEND_MESSAGES;

const GOOD: Found = Found {
    bot: NEEDED,
    everyone: VIEW,
    trader: Some(REPLY),
    refusal: None,
    tag_required: false,
    log: Some(LOG_NEEDED),
    reports: None,
    ping: None,
};

fn tags(names: &[(i64, &str)]) -> Vec<(i64, String)> {
    names.iter().map(|(id, name)| (*id, (*name).to_owned())).collect()
}

fn all_tags() -> BTreeMap<String, i64> {
    tag_uses().map(|(key, _)| (key.to_owned(), 1)).collect()
}

const fn overwrite(
    role: RoleId,
    allow: Permissions,
    deny: Permissions,
) -> PermissionOverwrite {
    PermissionOverwrite { allow, deny, kind: PermissionOverwriteType::Role(role) }
}

#[test]
fn tags_are_found_by_name() {
    let forum = tags(&[(1, "🟢 Available"), (2, "FOR SALE"), (3, "North America")]);

    let found = match_tags(&forum, &BTreeMap::new());

    let expected = [("available", 1), ("sell", 2), ("region:north_america", 3)];
    let expected: BTreeMap<_, _> =
        expected.into_iter().map(|(key, id)| (key.to_owned(), id)).collect();
    assert_eq!(found, expected);
}

#[test]
fn a_chosen_tag_stays_until_the_forum_loses_it() {
    let chosen = BTreeMap::from([("sell".to_owned(), 9)]);

    let kept = match_tags(&tags(&[(1, "Selling"), (9, "Offers")]), &chosen);
    let replaced = match_tags(&tags(&[(1, "Selling")]), &chosen);

    assert_eq!(kept.get("sell"), Some(&9));
    assert_eq!(replaced.get("sell"), Some(&1));
}

#[test]
fn a_role_overwrite_wins_over_everyone() {
    let everyone = RoleId::new(GUILD.get());
    let overwrites = [
        overwrite(TRADER, REPLY, Permissions::empty()),
        overwrite(everyone, Permissions::empty(), REPLY | POST),
    ];
    let of = |role| role_permissions(GUILD, REPLY | POST, role, &overwrites);

    assert_eq!(of(None), Permissions::empty());
    assert_eq!(of(Some((TRADER, Permissions::empty()))), REPLY);
}

#[test]
fn a_correct_setup_has_no_problems() {
    let reports =
        Found { reports: Some(LOG_NEEDED), ping: Some(Ping::Works), ..GOOD };

    for found in [GOOD, reports] {
        assert_eq!(problems(&found, &all_tags()), Vec::<String>::new());
    }
}

#[test]
fn each_mistake_is_named_once() {
    let cases = [
        (Found { bot: NEEDED - Permissions::ATTACH_FILES, ..GOOD }, "Attach Files"),
        (Found { everyone: VIEW | POST, ..GOOD }, "**Create Posts** for @everyone"),
        (Found { everyone: Permissions::empty(), ..GOOD }, "can't see the forum"),
        (
            Found { refusal: Some(RoleRefusal::BotNeedsManageRoles), ..GOOD },
            "I need the Manage Roles permission",
        ),
        (
            Found { everyone: VIEW | REPLY, ..GOOD },
            "**Send Messages in Posts** for @everyone",
        ),
        (Found { trader: Some(REPLY | POST), ..GOOD }, "for the trader role"),
        (Found { trader: Some(Permissions::empty()), ..GOOD }, "nobody can reply"),
        (Found { trader: None, everyone: VIEW | REPLY, ..GOOD }, "no trader role"),
        (Found { tag_required: true, ..GOOD }, "select tags"),
        (Found { log: None, ..GOOD }, "no log channel"),
        (Found { log: Some(VIEW | POST), ..GOOD }, "need these there: Embed Links"),
        (Found { reports: Some(VIEW), ..GOOD }, "write in the channel for reports"),
        (
            Found { log: None, reports: Some(LOG_NEEDED), ..GOOD },
            "nobody sees flagged replies",
        ),
        (Found { ping: Some(Ping::NotAllowed), ..GOOD }, "can't mention the role"),
        (Found { ping: Some(Ping::RoleDeleted), ..GOOD }, "reports was deleted"),
        (
            Found { trader: None, refusal: Some(RoleRefusal::Unknown), ..GOOD },
            "trader role was deleted",
        ),
    ];

    for (found, expected) in cases {
        let named = problems(&found, &all_tags());
        assert_eq!(named.len(), 1, "{named:?}");
        assert!(named.concat().contains(expected), "{named:?}");
    }
}

#[test]
fn missing_tags_are_listed() {
    let mut some = all_tags();
    some.remove("closed");
    some.remove("region:asia");

    let named = problems(&GOOD, &some).concat();

    assert!(named.contains("Closed, Asia"), "{named}");
}

#[test]
fn the_panel_has_every_way_in() {
    let panel = serde_json::to_value(message().to_message()).unwrap();
    let row = panel["components"][0]["components"].as_array().unwrap();
    let found: Vec<_> =
        row.iter().filter_map(|button| button["custom_id"].as_str()).collect();

    assert_eq!(found, [
        "market_new:sell",
        "market_new:trade",
        "market_new:buy",
        ids::MINE,
    ]);
}

#[test]
fn ids_carry_a_number_and_an_ending() {
    let close = format!("{}{}{}", ids::CLOSE, 12, ids::SURE);

    assert_eq!(ids::number(&close), Some(12));
    assert_eq!(ids::argument("market_new:sell"), "sell");
    assert_eq!(ids::number("market_edit:x"), None);
    assert_eq!(ids::number(ids::REPORT), None);
}

#[test]
fn new_members_wait() {
    let now = "2026-12-27T12:00:00Z".parse().unwrap();
    let joined = "2026-12-01T12:00:00Z".parse().ok();

    let ready = "2026-12-31T12:00:00Z".parse().ok();
    assert_eq!(wait_until(joined, 30, now), ready);
    assert_eq!(wait_until(joined, 26, now), None);
    assert_eq!(wait_until(None, 0, now), None);
    assert!(wait_until(None, 1, now).is_some());
}
