use party::action::EMOTE_COOLDOWN;
use party::{PartyModule, Rating};
use zayden_core::{Cooldown, CooldownScope, Module, RegistryBuilder};

const NAMES: [&str; 19] = [
    "tod",
    "nhie",
    "wyr",
    "mostlikely",
    "trivia",
    "trivia-config",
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
    "emote",
    "Report GIF",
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

        let json = serde_json::to_value(command.definition()).unwrap();
        if json.get("type").is_none_or(|kind| *kind == 1) {
            assert_eq!(name.to_lowercase(), name.as_ref());
        } else {
            assert_eq!(json["type"], 3, "{name}");
            assert!(
                json.get("description")
                    .is_none_or(|d| d.as_str().is_none_or(str::is_empty)),
                "{name}"
            );
        }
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
fn emote_action_autocompletes() {
    let parts = parts(Rating::Teen).unwrap();
    let command = parts.commands.get("emote").unwrap();
    let json = serde_json::to_value(command.definition()).unwrap();
    let action = &json["options"][0];
    assert_eq!(action["name"], "action");
    assert_eq!(action["autocomplete"], true);
    let user = &json["options"][1];
    assert_eq!(user["name"], "user");
    assert_eq!(user["type"], 6);
    assert_eq!(user["required"], true);
    assert!(parts.autocompletes.contains_key("emote"));
}

#[test]
fn emote_has_guild_user_cooldown() {
    let parts = parts(Rating::Teen).unwrap();
    assert_eq!(
        parts.commands["emote"].metadata().cooldown,
        Some(
            Cooldown::new(EMOTE_COOLDOWN, CooldownScope::GuildUser)
                .release_on_error()
        )
    );
    assert_eq!(parts.commands["tod"].metadata().cooldown, None);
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
fn trivia_config_is_manager_gated() {
    let parts = parts(Rating::Teen).unwrap();
    let command = parts.commands.get("trivia-config").unwrap();
    let json = serde_json::to_value(command.definition()).unwrap();
    assert_eq!(json["default_member_permissions"], "32");
    let trivia = parts.commands.get("trivia").unwrap();
    let json = serde_json::to_value(trivia.definition()).unwrap();
    assert!(
        json.get("default_member_permissions")
            .is_none_or(serde_json::Value::is_null)
    );
}

#[test]
fn trivia_config_has_review_correct_toggle() {
    let parts = parts(Rating::Teen).unwrap();
    let command = parts.commands.get("trivia-config").unwrap();
    let json = serde_json::to_value(command.definition()).unwrap();
    let sub = json["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| option["name"] == "review-correct")
        .unwrap();
    let enabled = &sub["options"].as_array().unwrap()[0];
    assert_eq!(enabled["name"], "enabled");
    assert_eq!(enabled["type"], 5);
    assert_eq!(enabled["required"], true);
}

#[test]
fn module_declares_task_kinds() {
    let module = PartyModule::new(Rating::Teen);
    assert_eq!(module.id(), "party");
    assert_eq!(module.task_kinds(), party::tasks::KINDS);
}
