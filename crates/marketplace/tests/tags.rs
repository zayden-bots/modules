use std::collections::BTreeMap;

use marketplace::countries::find;
use marketplace::fields::{Kind, Payer, Terms};
use marketplace::store::{Listing, Status};
use marketplace::tags::{PostTags, Tag, menu};
use serde_json::Value;
use zayden_app::applications::Slot;

const SELLING: i64 = 1;
const OPEN: i64 = 2;
const PENDING: i64 = 3;
const EUROPE: i64 = 4;
const GPU: i64 = 5;
const CPU: i64 = 6;
const RACK: i64 = 7;
const FEATURED: i64 = 8;
const TRUSTED: i64 = 9;

fn listing(status: Status) -> Option<Listing> {
    Some(Listing {
        id: 1,
        guild: 1,
        slot: Slot::Zayden,
        application: 300,
        owner: 7,
        kind: Kind::Sell,
        status,
        thread: Some(50),
        item: "RTX 3090".to_owned(),
        condition: "Good".to_owned(),
        price: "600 EUR".to_owned(),
        country: find("DE")?,
        ships_to: Some("EU".to_owned()),
        terms: Some(Terms {
            payer: Payer::Buyer,
            local_pickup: false,
            has_drives: false,
        }),
    })
}

fn forum() -> Vec<Tag> {
    [
        (SELLING, "Selling", false),
        (OPEN, "Available", false),
        (PENDING, "Pending", false),
        (EUROPE, "Europe", false),
        (GPU, "GPU", false),
        (CPU, "CPU", false),
        (RACK, "Rack", false),
        (FEATURED, "Featured", true),
        (TRUSTED, "Checked by staff", true),
    ]
    .map(|(id, name, staff_only)| Tag { id, name: name.to_owned(), staff_only })
    .into()
}

fn tags(status: Status, applied: &[i64]) -> Option<PostTags> {
    let listing = listing(status)?;
    Some(PostTags::new(&listing, forum(), &BTreeMap::new(), applied))
}

fn names(tags: &PostTags) -> Vec<&str> {
    tags.free().iter().map(|(tag, _)| tag.name.as_str()).collect()
}

#[test]
fn the_owner_picks_only_from_what_nobody_else_sets() {
    let tags = tags(Status::Open, &[]).unwrap();

    assert_eq!(names(&tags), ["GPU", "CPU", "Rack"]);
    assert_eq!(tags.room(), 2);
    let ours = [SELLING, OPEN, EUROPE];
    assert_eq!(tags.with(&[PENDING, FEATURED, 99]), ours);
    assert_eq!(tags.with(&[CPU]), [SELLING, OPEN, EUROPE, CPU]);
}

#[test]
fn a_change_of_status_keeps_the_picked_tags() {
    let applied = [SELLING, OPEN, EUROPE, GPU, FEATURED];
    let tags = tags(Status::Pending, &applied).unwrap();

    assert_eq!(tags.kept(), [SELLING, PENDING, EUROPE, FEATURED, GPU]);
}

#[test]
fn tags_of_staff_take_up_room() {
    let one = tags(Status::Open, &[FEATURED]).unwrap();
    assert_eq!(one.room(), 1);
    assert_eq!(one.with(&[GPU, CPU]), [SELLING, OPEN, EUROPE, FEATURED, GPU]);

    let two = tags(Status::Open, &[FEATURED, TRUSTED]).unwrap();
    assert_eq!(two.room(), 0);
    assert!(menu(1, &two).is_none());
}

#[test]
fn a_post_never_gets_more_than_five() {
    let applied = [GPU, CPU, RACK, FEATURED, TRUSTED];
    let tags = tags(Status::Open, &applied).unwrap();

    assert_eq!(tags.kept(), [SELLING, OPEN, EUROPE, FEATURED, TRUSTED]);
}

#[test]
fn one_tag_with_two_uses_is_set_once() {
    let chosen =
        BTreeMap::from([("sell".to_owned(), OPEN), ("available".to_owned(), OPEN)]);
    let listing = listing(Status::Open).unwrap();
    let tags = PostTags::new(&listing, forum(), &chosen, &[]);

    assert_eq!(tags.kept(), [OPEN, EUROPE]);
    assert!(names(&tags).contains(&"Selling"));
}

#[test]
fn the_menu_shows_what_is_on_the_post() {
    let tags = tags(Status::Open, &[SELLING, OPEN, EUROPE, CPU]).unwrap();
    let menu = serde_json::to_value(menu(1, &tags).unwrap()).unwrap();
    let menu = &menu["components"][0];

    assert_eq!(menu["custom_id"], "market_tag_pick:1");
    assert_eq!((&menu["min_values"], &menu["max_values"]), (&0.into(), &2.into()));
    let on: Vec<_> = menu["options"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|option| option["default"] == Value::Bool(true))
        .map(|option| option["label"].as_str().unwrap())
        .collect();
    assert_eq!(on, ["CPU"]);
}

#[test]
fn a_forum_without_other_tags_has_no_menu() {
    let some = forum().into_iter().filter(|tag| tag.id < GPU).collect();
    let listing = listing(Status::Open).unwrap();
    let tags = PostTags::new(&listing, some, &BTreeMap::new(), &[]);

    assert_eq!(tags.free(), []);
    assert!(menu(1, &tags).is_none());
}
