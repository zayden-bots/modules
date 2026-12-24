#[expect(dead_code, reason = "each test file uses only part of the helpers")]
mod common;

use std::collections::HashMap;
use std::sync::Arc;

use common::{BADGES, CASINO, Fake, LEVEL, MEMBER, STREAK, app};
use contracts::privacy::{DIRECT_MESSAGES, LEADERBOARDS};
use contracts::{PrivacyFeature, PrivacyGroup, PrivacySource, ProfileSection};
use profile::ProfileModule;
use profile::privacy::{changes, choices, features, menu, save, shown};
use serenity::all::Component;
use sqlx::PgPool;
use zayden_core::{CapabilityBuilder, Module};

struct Source(&'static [&'static PrivacyFeature]);

impl PrivacySource for Source {
    fn features(&self) -> &'static [&'static PrivacyFeature] {
        self.0
    }
}

static OTHERS: [&PrivacyFeature; 3] =
    [&LEADERBOARDS, &DIRECT_MESSAGES, &LEVEL.feature];
static TESTED: [&PrivacyFeature; 3] =
    [&LEVEL.feature, &CASINO.feature, &STREAK.feature];

/// The menu as Discord sends it back with a press.
fn sent(
    features: &[&'static PrivacyFeature],
    choices: &HashMap<String, bool>,
) -> serde_json::Result<Vec<Component>> {
    let menu = serde_json::to_string(&menu(features, choices))?;
    serde_json::from_str(&format!("[{menu}]"))
}

fn picked(keys: &[&PrivacyFeature]) -> Vec<String> {
    keys.iter().map(|feature| feature.key.to_owned()).collect()
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn features_are_grouped_and_listed_once(pool: PgPool) {
    let mut builder = CapabilityBuilder::new();
    builder.offer::<dyn PrivacySource>("leaderboard", Arc::new(Source(&OTHERS)));
    ProfileModule::new().provide(&mut builder);
    for info in [&BADGES, &CASINO, &LEVEL] {
        builder.offer::<dyn ProfileSection>("test", Arc::new(Fake::Panics(info)));
    }
    let caps = builder.build(app(&pool));

    let keys: Vec<_> =
        features(&caps).into_iter().map(|feature| feature.key).collect();

    assert_eq!(keys, [
        "test.level",
        "test.casino",
        "test.badges",
        "leaderboards",
        "direct_messages",
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_the_first_25_features_fit(pool: PgPool) {
    let many: Vec<&'static PrivacyFeature> = (0..30)
        .map(|n| {
            &*Box::leak(Box::new(PrivacyFeature {
                key: Box::leak(format!("test.{n}").into_boxed_str()),
                label: "Test",
                description: "Test.",
                group: PrivacyGroup::Other,
                default: true,
            }))
        })
        .collect();
    let mut builder = CapabilityBuilder::new();
    builder.offer::<dyn PrivacySource>("test", Arc::new(Source(many.leak())));
    ProfileModule::new().provide(&mut builder);
    let caps = builder.build(app(&pool));

    let features = features(&caps);

    assert_eq!(features.len(), 25);
    assert_eq!(features[0].key, "direct_messages");
    assert_eq!(features[24].key, "test.23");
}

#[test]
fn the_menu_selects_what_is_on() {
    let choices = HashMap::from([(CASINO.feature.key.to_owned(), false)]);

    let json = serde_json::to_value(menu(&TESTED, &choices)).unwrap();

    let menu = &json["components"][0];
    assert_eq!(menu["custom_id"], "profile_privacy");
    assert_eq!((&menu["min_values"], &menu["max_values"]), (&0.into(), &3.into()));
    let options: Vec<_> = menu["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| {
            (option["value"].as_str().unwrap(), option["default"].as_bool().unwrap())
        })
        .collect();
    assert_eq!(options, [
        ("test.level", true),
        ("test.casino", false),
        ("test.streak", false)
    ]);
}

#[test]
fn a_sent_menu_tells_what_it_showed() {
    let choices = HashMap::from([(CASINO.feature.key.to_owned(), false)]);
    let message = sent(&TESTED, &choices).unwrap();

    let all = shown(&message, &TESTED);
    assert_eq!(all, [
        (&LEVEL.feature, true),
        (&CASINO.feature, false),
        (&STREAK.feature, false)
    ]);

    let still_there = shown(&message, &[&CASINO.feature]);
    assert_eq!(still_there, [(&CASINO.feature, false)]);
}

#[test]
fn a_feature_the_menu_did_not_list_is_no_change() {
    let message = sent(&[&LEVEL.feature], &HashMap::new()).unwrap();

    let changes = changes(&shown(&message, &TESTED), &[]);

    assert_eq!(changes, [("test.level", false)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_changes_are_saved(pool: PgPool) {
    let message = sent(&TESTED, &HashMap::new()).unwrap();
    let selected = picked(&[&LEVEL.feature, &STREAK.feature]);

    let changed = changes(&shown(&message, &TESTED), &selected);
    save(&pool, MEMBER, &changed).await.unwrap();

    let saved = choices(&pool, MEMBER).await.unwrap();
    let expected = HashMap::from([
        ("test.casino".to_owned(), false),
        ("test.streak".to_owned(), true),
    ]);
    assert_eq!(saved, expected);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_old_menu_does_not_undo_a_later_choice(pool: PgPool) {
    let message = sent(&TESTED, &HashMap::new()).unwrap();
    save(&pool, MEMBER, &[("test.level", false)]).await.unwrap();
    let selected = picked(&[&LEVEL.feature]);

    let changed = changes(&shown(&message, &TESTED), &selected);
    save(&pool, MEMBER, &changed).await.unwrap();

    let saved = choices(&pool, MEMBER).await.unwrap();
    assert_eq!(saved.get("test.level"), Some(&false));
    assert_eq!(saved.get("test.casino"), Some(&false));
}
