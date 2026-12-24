use contracts::umbrella::{ADMIN, FUN, PLAY};
use party::action::EMOTE_COOLDOWN;
use party::{PartyModule, Rating};
use serde_json::Value;
use serenity::all::Permissions;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{
    CommandFragment,
    Cooldown,
    CooldownScope,
    Module,
    OverlapError,
    RegistryBuilder,
    RegistryParts,
};

const PATHS: [&str; 18] = [
    "play party tod",
    "play party nhie",
    "play party wyr",
    "play party mostlikely",
    "play party trivia",
    "fun 8ball",
    "fun rate",
    "fun choose",
    "fun reverse",
    "fun joke",
    "fun bored",
    "fun fortune",
    "fun ship",
    "fun spin",
    "fun emote",
    "fun pressf",
    "admin trivia",
    "admin qotd",
];

fn parts(rating: Rating) -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    PartyModule::new(rating).register(&mut builder)?;
    Ok(builder.into_parts())
}

fn fragment<'a>(
    parts: &'a RegistryParts,
    path: &str,
) -> Option<&'a dyn CommandFragment> {
    parts
        .fragments
        .iter()
        .map(|fragment| &**fragment)
        .find(|fragment| fragment_path(*fragment) == path)
}

fn definition(rating: Rating, path: &str) -> Option<Value> {
    let parts = parts(rating).ok()?;
    serde_json::to_value(fragment(&parts, path)?.definition()).ok()
}

fn names(node: &Value) -> Vec<&str> {
    node.get("options")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|option| option.get("name").and_then(Value::as_str))
        .collect()
}

#[test]
fn registers_the_fragments_and_only_the_report_command() {
    for rating in [Rating::Teen, Rating::Adult] {
        let parts = parts(rating).unwrap();
        let paths: Vec<_> = parts
            .fragments
            .iter()
            .map(|fragment| fragment_path(&**fragment))
            .collect();
        let commands: Vec<_> = parts.commands.keys().collect();

        assert_eq!(paths, PATHS);
        assert_eq!(commands, ["Report GIF"]);
        assert!(parts.autocompletes.is_empty());
    }
}

#[test]
fn fragments_belong_to_the_module_and_their_umbrella() {
    let parts = parts(Rating::Teen).unwrap();
    for fragment in &parts.fragments {
        let path = fragment_path(&**fragment);
        let umbrella = match path.split(' ').next() {
            Some("play") => &PLAY,
            Some("fun") => &FUN,
            _ => &ADMIN,
        };
        assert_eq!(fragment.umbrella(), umbrella, "{path}");
        assert_eq!(fragment.module(), Some("party"), "{path}");
    }
}

#[test]
fn report_gif_is_a_guild_message_command() {
    let parts = parts(Rating::Teen).unwrap();
    let command = parts.commands.get("Report GIF").unwrap();
    let json = serde_json::to_value(command.definition()).unwrap();

    assert_eq!(command.module(), Some("party"));
    assert_eq!(command.metadata().cooldown, None);
    assert_eq!(json["type"], 3);
    assert_eq!(json["name"], "Report GIF");
    assert_eq!(json["contexts"], serde_json::json!([0]));
}

#[test]
fn only_emote_has_a_cooldown() {
    let parts = parts(Rating::Teen).unwrap();
    let cooldown =
        Cooldown::new(EMOTE_COOLDOWN, CooldownScope::GuildUser).release_on_error();

    for fragment in &parts.fragments {
        let path = fragment_path(&**fragment);
        let expected = (path == "fun emote").then_some(cooldown);
        assert_eq!(fragment.metadata().cooldown, expected, "{path}");
    }
}

#[test]
fn only_the_admin_groups_need_manage_server() {
    let parts = parts(Rating::Teen).unwrap();
    for fragment in &parts.fragments {
        let path = fragment_path(&**fragment);
        let expected = if path.starts_with("admin ") {
            Permissions::MANAGE_GUILD
        } else {
            Permissions::empty()
        };
        assert_eq!(fragment.metadata().required_perms, expected, "{path}");
    }
}

#[test]
fn adult_spin_requires_a_player() {
    for (rating, required) in [(Rating::Adult, true), (Rating::Teen, false)] {
        let spin = definition(rating, "fun spin").unwrap();
        let player = &spin["options"][0];

        assert_eq!(player["name"], "player");
        assert_eq!(player["required"].as_bool().unwrap_or(false), required);
    }
}

#[test]
fn emote_action_autocompletes() {
    let emote = definition(Rating::Teen, "fun emote").unwrap();

    assert_eq!(names(&emote), ["action", "user"]);
    assert_eq!(emote["options"][0]["autocomplete"], true);
    assert_eq!(emote["options"][1]["type"], 6);
    assert_eq!(emote["options"][1]["required"], true);
}

#[test]
fn only_adult_emote_offers_a_style() {
    let emote = definition(Rating::Adult, "fun emote").unwrap();

    assert_eq!(names(&emote), ["action", "user", "style"]);
}

#[test]
fn play_trivia_has_a_source_that_autocompletes() {
    let trivia = definition(Rating::Teen, "play party trivia").unwrap();

    assert_eq!(trivia["type"], 1);
    assert_eq!(trivia["description"], "Start a trivia round.");
    assert_eq!(names(&trivia), ["source", "reveal", "custom", "answer"]);
    let source = &trivia["options"][0];
    assert_eq!(source["autocomplete"], true);
    assert!(!source["required"].as_bool().unwrap_or(false));
}

#[test]
fn qotd_is_a_group_of_three() {
    let qotd = definition(Rating::Teen, "admin qotd").unwrap();

    assert_eq!(qotd["type"], 2);
    assert_eq!(names(&qotd), ["setup", "now", "skip"]);
    assert_eq!(names(&qotd["options"][0]), ["channel", "hour"]);
}

#[test]
fn trivia_config_is_a_group_of_seven() {
    let config = definition(Rating::Teen, "admin trivia").unwrap();

    assert_eq!(config["type"], 2);
    assert_eq!(names(&config), [
        "show",
        "reveal",
        "review-channel",
        "review-correct",
        "question-add",
        "questions",
        "question-disable",
    ]);
    let enabled = &config["options"][3]["options"][0];
    assert_eq!(enabled["name"], "enabled");
    assert_eq!(enabled["type"], 5);
    assert_eq!(enabled["required"], true);
}

#[test]
fn assembled_commands_fit_discords_limits() {
    for rating in [Rating::Teen, Rating::Adult] {
        let commands = assemble(&parts(rating).unwrap().fragments, |_| true);

        assert_eq!(commands.len(), 3);
        assert_eq!(check_limits(&commands), Ok(()));
    }
}

#[test]
fn module_declares_task_kinds() {
    let module = PartyModule::new(Rating::Teen);
    assert_eq!(module.id(), "party");
    assert_eq!(module.task_kinds(), party::tasks::KINDS);
}
