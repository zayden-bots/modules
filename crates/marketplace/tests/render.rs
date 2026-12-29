use std::collections::BTreeMap;

use marketplace::countries::{COUNTRIES, Region, find};
use marketplace::fields::{Kind, Payer, Terms};
use marketplace::render::{buttons, embed, first_message, tags, title};
use marketplace::store::{Listing, Status};
use serde_json::Value;
use zayden_app::applications::Slot;

fn listing(kind: Kind, status: Status) -> Option<Listing> {
    Some(Listing {
        id: 1,
        guild: 1,
        slot: Slot::Zayden,
        application: 300,
        owner: 7,
        kind,
        status,
        thread: Some(50),
        item: "RTX *3090*".to_owned(),
        condition: "Good".to_owned(),
        price: "600 EUR".to_owned(),
        country: find("US")?,
        ships_to: (kind != Kind::Buy).then(|| "EU".to_owned()),
        terms: (kind != Kind::Buy).then_some(Terms {
            payer: Payer::Buyer,
            local_pickup: true,
            has_drives: true,
        }),
    })
}

fn json(value: &impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap_or_default()
}

fn ids(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(id)) = map.get("custom_id") {
                found.push(id.clone());
            }
            map.values().for_each(|value| ids(value, found));
        },
        Value::Array(list) => list.iter().for_each(|value| ids(value, found)),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {},
    }
}

fn button_ids(status: Status) -> Option<Vec<String>> {
    let mut found = Vec::new();
    ids(&json(&buttons(&listing(Kind::Sell, status)?)), &mut found);
    Some(found)
}

#[test]
fn titles_name_the_kind_and_the_country() {
    let us = find("US").unwrap();

    assert_eq!(title(Kind::Sell, us, "RTX 3090"), "[FS] [US] RTX 3090");
    assert_eq!(title(Kind::Trade, us, "RTX 3090"), "[FT] [US] RTX 3090");
    assert_eq!(title(Kind::Buy, us, "RTX 3090"), "[WTB] [US] RTX 3090");
}

#[test]
fn the_longest_title_fits() {
    let long = title(Kind::Buy, find("US").unwrap(), &"ö".repeat(200));

    assert!(long.chars().count() <= 100, "{long}");
}

#[test]
fn tags_that_are_not_set_up_are_left_out() {
    let known: BTreeMap<String, i64> =
        [("sell", 1), ("available", 2), ("pending", 3), ("region:north_america", 4)]
            .map(|(key, id)| (key.to_owned(), id))
            .into();

    assert_eq!(tags(&listing(Kind::Sell, Status::Open).unwrap(), &known), [1, 2, 4]);
    assert_eq!(tags(&listing(Kind::Sell, Status::Pending).unwrap(), &known), [
        1, 3, 4
    ]);
    assert_eq!(tags(&listing(Kind::Buy, Status::Closed).unwrap(), &known), [4]);
}

#[test]
fn all_tags_fit_in_a_forum() {
    const TYPES_AND_STATUSES: usize = 6;

    assert!(TYPES_AND_STATUSES + Region::ALL.len() <= 20);
}

#[test]
fn an_embed_full_of_markdown_fits() {
    let longest = COUNTRIES.iter().max_by_key(|c| c.name.len()).unwrap();
    for kind in Kind::ALL {
        let mut listing = listing(kind, Status::Open).unwrap();
        listing.item = "*".repeat(80);
        listing.condition = "*".repeat(600);
        listing.price = "*".repeat(300);
        listing.ships_to = listing.ships_to.map(|_| "*".repeat(100));
        listing.country = longest;
        let embed = json(&embed(&listing, &"n".repeat(300), &"h".repeat(200)));

        let text = embed["description"].as_str().unwrap();
        let author = embed["author"]["name"].as_str().unwrap();
        assert!(text.chars().count() <= 4096, "{kind:?}");
        assert!(author.chars().count() <= 256);
    }
}

#[test]
fn what_members_typed_is_escaped() {
    let embed =
        json(&embed(&listing(Kind::Sell, Status::Open).unwrap(), "Ann", "history"));
    let text = embed["description"].as_str().unwrap();

    assert!(text.contains(r"RTX \*3090\*"), "{text}");
    assert!(text.contains("**Ships from:** United States"), "{text}");
}

#[test]
fn the_history_stands_apart_from_what_members_typed() {
    let listing = listing(Kind::Sell, Status::Open).unwrap();
    let embed = json(&embed(&listing, "Ann", "No confirmed trades yet"));

    let field = &embed["fields"][0];
    assert_eq!(field["name"], "Trade history");
    assert_eq!(field["value"], "No confirmed trades yet");
    let text = embed["description"].as_str().unwrap();
    assert!(!text.contains("confirmed"), "{text}");
}

#[test]
fn every_post_carries_the_notice() {
    for kind in Kind::ALL {
        for status in [Status::Open, Status::Pending, Status::Closed] {
            let embed = json(&embed(&listing(kind, status).unwrap(), "Ann", ""));
            let notice = embed["footer"]["text"].as_str().unwrap();

            assert!(notice.starts_with("Not verified by this server."), "{notice}");
        }
    }
}

#[test]
fn a_closed_post_can_still_be_reported() {
    let closed = button_ids(Status::Closed).unwrap();

    assert_eq!(closed, ["market_history", "market_report"]);
}

#[test]
fn the_buttons_of_the_owner_are_on_the_post() {
    // It is still posting when its first message is written.
    for status in [Status::Posting, Status::Open] {
        assert_eq!(button_ids(status).unwrap(), [
            "market_interested",
            "market_history",
            "market_report",
            "market_edit:1",
            "market_tags:1",
            "market_sold:1",
            "market_close:1",
        ]);
    }
    assert_eq!(button_ids(Status::Pending).unwrap(), [
        "market_interested",
        "market_history",
        "market_report",
        "market_close:1",
    ]);
}

#[test]
fn a_row_has_at_most_five_buttons() {
    for kind in Kind::ALL {
        let rows = json(&buttons(&listing(kind, Status::Open).unwrap()));

        for row in rows.as_array().unwrap() {
            assert!(row["components"].as_array().unwrap().len() <= 5, "{row}");
        }
    }
}

#[test]
fn only_the_owner_is_mentioned() {
    let post = first_message(
        &listing(Kind::Sell, Status::Open).unwrap(),
        "Ann",
        "",
        Some("https://youtu.be/abc"),
    );

    assert_eq!(post.content.as_deref(), Some("<@7>\nhttps://youtu.be/abc"));
    let allowed = json(&post.allowed_mentions);
    assert_eq!(allowed["users"], serde_json::json!(["7"]));
    assert_eq!(allowed["parse"], serde_json::json!([]));
}
