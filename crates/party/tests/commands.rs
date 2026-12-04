use party::{PartyModule, Rating};
use zayden_core::{Module, RegistryBuilder};

const NAMES: [&str; 16] = [
    "tod",
    "nhie",
    "wyr",
    "mostlikely",
    "trivia",
    "spin",
    "ship",
    "8ball",
    "rate",
    "choose",
    "reverse",
    "pressf",
    "joke",
    "bored",
    "fortune",
    "qotd",
];

fn parts(
    rating: Rating,
) -> Result<zayden_core::RegistryParts, zayden_core::OverlapError> {
    let mut builder = RegistryBuilder::new();
    PartyModule::new(rating).register(&mut builder)?;
    Ok(builder.into_parts())
}

#[test]
fn registers_every_command() {
    let parts = parts(Rating::Teen).unwrap();
    assert_eq!(parts.commands.len(), NAMES.len());
    for name in NAMES {
        assert!(parts.commands.contains_key(name), "missing {name}");
    }
}

#[test]
fn commands_are_guild_only_and_well_formed() {
    let parts = parts(Rating::Adult).unwrap();
    for (name, command) in &parts.commands {
        assert_eq!(command.module(), Some("party"));
        assert!(name.len() <= 32);
        assert_eq!(name.to_lowercase(), name.as_ref());

        let json = serde_json::to_value(command.definition()).unwrap();
        assert_eq!(json["name"], name.as_ref());
        assert_eq!(json["contexts"], serde_json::json!([0]), "{name}");
    }
}

fn spin_player_required(rating: Rating) -> Option<bool> {
    let parts = parts(rating).ok()?;
    let command = parts.commands.get("spin")?;
    let json = serde_json::to_value(command.definition()).ok()?;
    let option = json.get("options")?.get(0)?;
    assert_eq!(option.get("name")?, "player");
    Some(option.get("required").and_then(serde_json::Value::as_bool) == Some(true))
}

#[test]
fn adult_spin_requires_a_player() {
    assert_eq!(spin_player_required(Rating::Adult), Some(true));
    assert_eq!(spin_player_required(Rating::Teen), Some(false));
}

#[test]
fn qotd_is_manager_gated() {
    for rating in [Rating::Teen, Rating::Adult] {
        let parts = parts(rating).unwrap();
        let command = parts.commands.get("qotd").unwrap();
        let json = serde_json::to_value(command.definition()).unwrap();
        assert_eq!(json["default_member_permissions"], "32");
        let names: Vec<&str> = json["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|option| option["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["setup", "now", "skip"]);
    }
}

#[test]
fn module_declares_task_kinds() {
    let module = PartyModule::new(Rating::Teen);
    assert_eq!(module.id(), "party");
    assert_eq!(module.task_kinds(), party::tasks::KINDS);
}
