use contracts::umbrella::PLAY;
use jellyfin::JellyfinModule;
use serde_json::Value;
use serenity::all::Permissions;
use watch::WatchModule;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{Module, OverlapError, RegistryBuilder, RegistryParts};

fn parts(modules: &[&dyn Module]) -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    for module in modules {
        module.register(&mut builder)?;
    }
    builder.check()?;
    Ok(builder.into_parts())
}

fn paths(parts: &RegistryParts) -> Vec<String> {
    parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect()
}

fn option_names(definition: &Value) -> Option<Vec<&str>> {
    definition
        .get("options")?
        .as_array()?
        .iter()
        .map(|option| option.get("name")?.as_str())
        .collect()
}

#[test]
fn trivia_is_the_only_fragment() {
    let parts = parts(&[&WatchModule::new(None)]).unwrap();
    assert_eq!(paths(&parts), ["play jellyfin trivia"]);

    let trivia = &parts.fragments[0];
    assert_eq!(trivia.umbrella(), &PLAY);
    assert_eq!(trivia.module(), Some("jellyfin"));
    assert_eq!(trivia.metadata().required_perms, Permissions::empty());
    assert_eq!(trivia.metadata().cooldown, None);
}

#[test]
fn trivia_keeps_its_options() {
    let parts = parts(&[&WatchModule::new(None)]).unwrap();
    let json = serde_json::to_value(parts.fragments[0].definition()).unwrap();

    assert_eq!(json["type"], 1);
    assert_eq!(json["description"], "A question from watch history");
    assert_eq!(option_names(&json).unwrap(), ["scope", "tier"]);
    assert_eq!(json["options"][0]["required"], true);
    assert_eq!(json["options"][0]["choices"].as_array().unwrap().len(), 2);
    assert_eq!(json["options"][1]["choices"].as_array().unwrap().len(), 3);
}

#[test]
fn the_command_keeps_the_other_subcommands() {
    let parts = parts(&[&WatchModule::new(None)]).unwrap();
    let names: Vec<&str> = parts.commands.keys().map(AsRef::as_ref).collect();
    assert_eq!(names, ["watch"]);
    assert_eq!(parts.commands["watch"].module(), Some("jellyfin"));

    let json = serde_json::to_value(parts.commands["watch"].definition()).unwrap();
    assert_eq!(option_names(&json).unwrap(), [
        "justwatch",
        "binge",
        "warnings",
        "streak",
        "privacy",
        "recommend",
        "party"
    ]);
    assert!(parts.autocompletes.contains_key("watch"));
}

#[test]
fn both_crates_share_the_jellyfin_group() {
    let parts =
        parts(&[&JellyfinModule::new(None), &WatchModule::new(None)]).unwrap();
    assert_eq!(paths(&parts), ["play jellyfin guess", "play jellyfin trivia"]);

    let commands = assemble(&parts.fragments, |module| module == "jellyfin");
    assert_eq!(check_limits(&commands), Ok(()));
    let json = serde_json::to_value(&commands).unwrap();
    assert_eq!(json.as_array().unwrap().len(), 1);
    assert_eq!(option_names(&json[0]).unwrap(), ["jellyfin"]);
    assert_eq!(option_names(&json[0]["options"][0]).unwrap(), ["guess", "trivia"]);

    assert!(assemble(&parts.fragments, |_| false).is_empty());
}
