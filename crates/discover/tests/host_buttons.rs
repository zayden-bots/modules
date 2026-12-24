use contracts::{HostCatalog, HostOffer};
use discover::freegames::{Giveaway, game_name, host_buttons, parse_gamerpower};
use serde_json::Value;

const GIVEAWAYS: &[u8] = include_bytes!("fixtures/gamerpower_giveaways.json");

struct Games(&'static [&'static str]);

impl HostCatalog for Games {
    fn find(&self, title: &str) -> Option<HostOffer> {
        self.0.iter().find(|name| **name == title).map(|name| HostOffer {
            name: (*name).to_owned(),
            button_id: format!("order:{name}"),
        })
    }
}

fn giveaway(title: &str) -> Giveaway {
    Giveaway {
        id: 1,
        title: title.to_owned(),
        worth: None,
        platforms: String::new(),
        ends: None,
        url: "https://www.gamerpower.com/1".to_owned(),
    }
}

fn buttons(titles: &[&str], games: &Games) -> Vec<(String, String)> {
    let items: Vec<_> = titles.iter().map(|title| giveaway(title)).collect();
    let row = serde_json::to_value(host_buttons(&items, games)).unwrap_or_default();
    let text = |button: &Value, key: &str| {
        button.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
    };
    row.get("components")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|button| (text(button, "label"), text(button, "custom_id")))
        .collect()
}

#[test]
fn the_name_in_a_giveaway_title() {
    for (title, name) in [
        (r"Die Young \(IndieGala\) Giveaway", "Die Young"),
        ("Palworld (Steam) Key Giveaway", "Palworld"),
        ("Palworld Steam Key Giveaway", "Palworld"),
        ("Foo (2020) (Epic Games) Giveaway", "Foo (2020)"),
        ("Palworld", "Palworld"),
        ("Giveaway", "Giveaway"),
        ("", ""),
    ] {
        assert_eq!(game_name(title), name, "{title}");
    }
}

#[test]
fn a_real_giveaway_gets_its_button() {
    let items = parse_gamerpower(200, GIVEAWAYS).unwrap();
    let row = host_buttons(&items, &Games(&["Strange Antiquities"])).unwrap();
    let row = serde_json::to_value(row).unwrap();
    assert_eq!(row["components"].as_array().unwrap().len(), 1);
    assert_eq!(row["components"][0]["custom_id"], "order:Strange Antiquities");
}

#[test]
fn the_label_names_the_game_when_there_are_several() {
    let games = Games(&["Palworld", "Rust"]);
    assert_eq!(buttons(&["Palworld (Steam) Giveaway"], &games), [(
        "Host a server".to_owned(),
        "order:Palworld".to_owned()
    )]);
    assert_eq!(buttons(&["Palworld Giveaway", "Chess Giveaway"], &games), [(
        "Host a server: Palworld".to_owned(),
        "order:Palworld".to_owned()
    )]);
}

#[test]
fn one_button_per_game_and_none_without_a_match() {
    let games = Games(&["Palworld", "Rust"]);
    let titles = ["Palworld Giveaway", "Palworld (Steam) Giveaway", "Rust Giveaway"];
    let ids: Vec<_> =
        buttons(&titles, &games).into_iter().map(|(_, id)| id).collect();
    assert_eq!(ids, ["order:Palworld", "order:Rust"]);
    assert!(host_buttons(&[giveaway("Chess Giveaway")], &games).is_none());
    assert!(host_buttons(&[], &games).is_none());
}

#[test]
fn a_row_holds_at_most_five() {
    let names = ["A", "B", "C", "D", "E", "F"];
    assert_eq!(buttons(&names, &Games(&["A", "B", "C", "D", "E", "F"])).len(), 5);
}
