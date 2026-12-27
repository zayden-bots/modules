use marketplace::fields::{Details, Kind, Payer, Terms};
use marketplace::modals;
use serde_json::Value;
use serenity::all::CreateModal;

fn full() -> Details {
    Details {
        item: "i".repeat(80),
        condition: "c".repeat(600),
        price: "p".repeat(100),
        country: "Germany".to_owned(),
        ships_to: "s".repeat(100),
    }
}

const TERMS: Terms =
    Terms { payer: Payer::Split, local_pickup: true, has_drives: false };

fn json(modal: &CreateModal<'_>) -> Value {
    serde_json::to_value(modal).unwrap_or_default()
}

fn all(details: &Details) -> Vec<Value> {
    let mut modals = vec![json(&modals::report())];
    for kind in Kind::ALL {
        let terms = (kind != Kind::Buy).then_some(TERMS);
        modals.extend([
            json(&modals::details(kind, details)),
            json(&modals::edit(i64::MAX, kind, details, terms)),
            json(&modals::sold(i64::MAX, kind)),
        ]);
        if kind != Kind::Buy {
            modals.push(json(&modals::media(kind)));
        }
    }
    modals
}

fn chars(value: &Value) -> usize {
    value.as_str().unwrap_or_default().chars().count()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn field<'a>(modal: &'a Value, id: &str) -> &'a Value {
    list(&modal["components"])
        .iter()
        .map(|label| &label["component"])
        .find(|component| component["custom_id"] == id)
        .unwrap_or(&Value::Null)
}

#[test]
fn every_modal_is_within_the_limits() {
    for modal in all(&full()).iter().chain(&all(&Details::default())) {
        let labels = list(&modal["components"]);
        assert!((1..=5).contains(&labels.len()), "{modal}");
        assert!((1..=45).contains(&chars(&modal["title"])), "{modal}");
        assert!((1..=100).contains(&chars(&modal["custom_id"])), "{modal}");

        for label in labels {
            assert!((1..=45).contains(&chars(&label["label"])), "{label}");
            assert!(chars(&label["description"]) <= 100, "{label}");
            let input = &label["component"];
            assert!(chars(&input["placeholder"]) <= 100, "{input}");
            if let Some(max) = input["max_length"].as_u64() {
                assert!(chars(&input["value"]) as u64 <= max, "{input}");
            }
            for option in list(&input["options"]) {
                assert!((1..=100).contains(&chars(&option["label"])), "{option}");
                assert!((1..=100).contains(&chars(&option["value"])), "{option}");
            }
        }
    }
}

#[test]
fn a_draft_fills_the_form_in() {
    let modal = json(&modals::details(Kind::Sell, &full()));

    assert_eq!(modal["custom_id"], "market_details:sell");
    assert_eq!(field(&modal, "item")["value"], "i".repeat(80));
    assert_eq!(field(&modal, "country")["value"], "Germany");
    assert_eq!(field(&modal, "ships_to")["value"], "s".repeat(100));
}

#[test]
fn a_new_form_has_no_empty_values() {
    let modal = json(&modals::details(Kind::Sell, &Details::default()));

    assert!(field(&modal, "item").get("value").is_none_or(Value::is_null));
}

#[test]
fn the_rules_are_all_required() {
    let sell = json(&modals::media(Kind::Sell));
    let buy = json(&modals::details(Kind::Buy, &Details::default()));

    for (modal, count) in [(sell, 4), (buy, 3)] {
        let rules = field(&modal, "rules");
        assert_eq!(list(&rules["options"]).len(), count);
        assert_eq!(rules["min_values"], count);
        assert_eq!(rules["max_values"], count);
        assert_eq!(rules["required"], true);
    }
}

#[test]
fn files_and_options_can_be_left_out() {
    let modal = json(&modals::media(Kind::Trade));

    for id in ["files", "options", "link"] {
        assert_eq!(field(&modal, id)["required"], false, "{id}");
    }
    assert_eq!(field(&modal, "files")["max_values"], 10);
    let types = &field(&modal, "files")["file_types"];
    assert_eq!(*types, serde_json::json!(["video", "image"]));
}

#[test]
fn an_edit_shows_what_was_chosen() {
    let modal = json(&modals::edit(1, Kind::Sell, &full(), Some(TERMS)));
    let ticked = |id| {
        list(&field(&modal, id)["options"])
            .iter()
            .filter(|option| option["default"] == true)
            .map(|option| option["value"].as_str().unwrap_or_default())
            .collect::<Vec<_>>()
    };

    assert_eq!(ticked("payer"), ["split"]);
    assert_eq!(ticked("options"), ["local_pickup"]);
}

#[test]
fn an_item_on_video_cannot_be_swapped() {
    let sell = json(&modals::edit(1, Kind::Sell, &full(), Some(TERMS)));
    let buy = json(&modals::edit(1, Kind::Buy, &full(), None));

    assert!(field(&sell, "item").is_null());
    assert!(field(&sell, "country").is_null());
    assert_eq!(field(&buy, "item")["value"], "i".repeat(80));
    assert_eq!(field(&buy, "country")["value"], "Germany");
}
