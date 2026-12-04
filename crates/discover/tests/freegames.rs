use discover::FetchError;
use discover::freegames::{
    self,
    EpicGame,
    EpicOffers,
    Giveaway,
    Store,
    classify,
    epic_description,
    gamerpower_description,
    parse_epic,
    parse_gamerpower,
};
use jiff::Timestamp;
use serde_json::{Value, json};

const GIVEAWAYS: &[u8] = include_bytes!("fixtures/gamerpower_giveaways.json");
const EPIC_GIVEAWAYS: &[u8] = include_bytes!("fixtures/gamerpower_epic.json");
const NONE: &[u8] = include_bytes!("fixtures/gamerpower_none.json");
const EPIC: &[u8] = include_bytes!("fixtures/epic_promotions.json");
const EPIC_BAD: &[u8] = include_bytes!("fixtures/epic_bad_shape.json");

const ATTRIBUTION: &str = "https://www.gamerpower.com";

const fn now() -> Timestamp {
    Timestamp::constant(1_796_342_400 + 43_200, 0)
}

fn with_extra(extra: Vec<Value>) -> serde_json::Result<Vec<u8>> {
    let mut items: Vec<Value> = serde_json::from_slice(GIVEAWAYS)?;
    items.extend(extra);
    serde_json::to_vec(&items)
}

fn giveaway(id: i64, url_len: usize) -> Giveaway {
    Giveaway {
        id,
        title: "a".repeat(100),
        worth: Some("$19.99".to_owned()),
        platforms: "b".repeat(80),
        ends: Some("2026-12-10".to_owned()),
        url: format!("https://www.gamerpower.com/{}", "x".repeat(url_len)),
    }
}

#[test]
fn parses_the_gamerpower_fixture() {
    let items = parse_gamerpower(200, GIVEAWAYS).unwrap();
    let ids: Vec<i64> = items.iter().map(|g| g.id).collect();
    assert_eq!(ids, [1294, 3870, 3869]);
    let first = items.first().unwrap();
    assert_eq!(first.title, r"Die Young \(IndieGala\) Giveaway");
    assert_eq!(first.worth.as_deref(), Some("$19.99"));
    assert_eq!(first.ends, None);
    assert_eq!(first.platforms, "PC, DRM-Free");

    let epic = parse_gamerpower(200, EPIC_GIVEAWAYS).unwrap();
    let strange = epic.iter().find(|g| g.id == 3869).unwrap();
    assert_eq!(strange.ends.as_deref(), Some("2026-12-10"));
}

#[test]
fn empty_and_malformed_bodies() {
    assert_eq!(parse_gamerpower(201, NONE).unwrap(), Vec::new());
    assert!(matches!(
        parse_gamerpower(200, br#"{"status":0}"#),
        Err(FetchError::Shape(_))
    ));
}

#[test]
fn skips_unsafe_and_duplicate_items() {
    let body = with_extra(vec![
        json!({"id": 9, "title": "x", "open_giveaway_url": "javascript:alert(1)", "gamerpower_url": "https://evil.example/x"}),
        json!({"id": 10, "title": "y", "open_giveaway_url": "https://evil.example/open"}),
        json!({"id": 1294, "title": "dup", "open_giveaway_url": "https://www.gamerpower.com/open/dup"}),
        json!({"id": 0, "title": "zero", "open_giveaway_url": "https://www.gamerpower.com/open/zero"}),
        json!({"id": 11, "title": "   ", "open_giveaway_url": "https://www.gamerpower.com/open/blank"}),
        json!("not an object"),
    ])
    .unwrap();
    let items = parse_gamerpower(200, &body).unwrap();
    let ids: Vec<i64> = items.iter().map(|g| g.id).collect();
    assert_eq!(ids, [1294, 3870, 3869]);
    assert_eq!(items.first().unwrap().title, r"Die Young \(IndieGala\) Giveaway");
}

#[test]
fn cleans_hostile_titles() {
    let title = format!("line one\n@everyone **bold** {}", "a".repeat(300));
    let body = with_extra(vec![json!({
        "id": 12,
        "title": title,
        "worth": "free!",
        "end_date": "soon",
        "open_giveaway_url": "https://www.gamerpower.com/open/x"
    })])
    .unwrap();
    let items = parse_gamerpower(200, &body).unwrap();
    let cleaned = items.iter().find(|g| g.id == 12).unwrap();
    assert!(!cleaned.title.contains('\n'));
    assert!(cleaned.title.replace('\\', "").chars().count() <= 100);
    assert!(cleaned.title.contains(r"\*\*bold\*\*"));
    assert_eq!(cleaned.worth, None);
    assert_eq!(cleaned.ends, None);
}

#[test]
fn parses_epic_promotions() {
    let games = parse_epic(EPIC).unwrap();
    let offers = classify(&games, now());
    let current: Vec<&str> =
        offers.current.iter().map(|g| g.title.as_str()).collect();
    let upcoming: Vec<&str> =
        offers.upcoming.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(current, ["Strange Antiquities"]);
    assert_eq!(upcoming, ["Mystery Game 1 - Holiday Sale 2026"]);
    assert!(matches!(parse_epic(EPIC_BAD), Err(FetchError::Shape(_))));
}

#[test]
fn classification_follows_the_clock() {
    let games = parse_epic(EPIC).unwrap();
    let later =
        Timestamp::constant(1_796_342_400 + 6 * 86_400 + 16 * 3600 + 1800, 0);
    let offers = classify(&games, later);
    let current: Vec<&str> =
        offers.current.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(current, ["Mystery Game 1 - Holiday Sale 2026"]);
    assert!(!current.contains(&"Strange Antiquities"));
}

#[test]
fn epic_description_stays_within_the_embed_limit() {
    let game = |n: i64| EpicGame {
        title: "*".repeat(100).replace('*', "\\*"),
        starts: Timestamp::constant(1_796_342_400 + n, 0),
        ends: Timestamp::constant(1_796_342_400 + 1_000_000 + n, 0),
    };
    let offers = EpicOffers {
        current: (0..20).map(game).collect(),
        upcoming: (20..40).map(game).collect(),
    };
    let text = epic_description(&offers, now());
    assert!(text.encode_utf16().count() <= 4096);
    assert!(text.contains(freegames::EPIC_STORE_URL));
}

#[test]
fn gamerpower_description_counts_utf16_units() {
    let items: Vec<Giveaway> = (1..=25)
        .map(|id| Giveaway {
            title: "🎮".repeat(100),
            platforms: "🎮".repeat(80),
            ..giveaway(id, 60)
        })
        .collect();
    let text = gamerpower_description(&items, None);
    assert!(text.encode_utf16().count() <= 4096);
    assert!(text.contains(ATTRIBUTION));
}

#[test]
fn unsafe_open_url_falls_back_to_the_gamerpower_url() {
    let body = with_extra(vec![json!({
        "id": 13,
        "title": "fallback",
        "open_giveaway_url": "https://evil.example/open",
        "gamerpower_url": "https://www.gamerpower.com/fallback"
    })])
    .unwrap();
    let items = parse_gamerpower(200, &body).unwrap();
    let fallback = items.iter().find(|g| g.id == 13).unwrap();
    assert_eq!(fallback.url, "https://www.gamerpower.com/fallback");
}

#[test]
fn gamerpower_description_stays_within_the_embed_limit() {
    let items: Vec<Giveaway> = (1..=25).map(|id| giveaway(id, 60)).collect();
    let text = gamerpower_description(&items, Some("Heading"));
    assert!(text.chars().count() <= 4096);
    assert_eq!(text.lines().filter(|l| l.starts_with("• ")).count(), 10);
    assert!(text.contains("…and 15 more"));
    assert!(text.contains(ATTRIBUTION));
    assert!(text.starts_with("**Heading**"));
}

#[test]
fn gamerpower_description_drops_lines_that_do_not_fit() {
    let items: Vec<Giveaway> = (1..=25).map(|id| giveaway(id, 480)).collect();
    let text = gamerpower_description(&items, None);
    assert!(text.chars().count() <= 4096);
    assert!(text.contains("more on GamerPower."));
    assert!(text.contains(ATTRIBUTION));
}

#[test]
fn gamerpower_description_formats_a_line() {
    let mut item = giveaway(1, 3);
    item.platforms = String::new();
    item.ends = None;
    item.worth = None;
    let text = gamerpower_description(&[item], None);
    assert!(text.contains(&format!(
        "• **[{}](https://www.gamerpower.com/xxx)** · free\n",
        "a".repeat(100)
    )));
}

#[test]
fn empty_description() {
    let text = gamerpower_description(&[], None);
    assert!(text.starts_with("No free game giveaways right now."));
    assert!(text.contains(ATTRIBUTION));
}

#[test]
fn epic_description_links_the_store() {
    let offers = classify(&parse_epic(EPIC).unwrap(), now());
    let text = epic_description(&offers, now());
    assert!(text.contains(freegames::EPIC_STORE_URL));
    assert!(text.contains("<t:"));
    assert!(text.contains("**Coming next**"));
    assert!(
        !epic_description(&EpicOffers::default(), now()).contains("Coming next")
    );
}

#[test]
fn store_urls() {
    assert_eq!(freegames::gamerpower_url(Store::All), freegames::GAMERPOWER_URL);
    assert!(
        freegames::gamerpower_url(Store::Epic)
            .ends_with("&platform=epic-games-store")
    );
    assert_eq!(Store::from_choice("gog"), Some(Store::Gog));
    assert_eq!(Store::from_choice("nope"), None);
}
