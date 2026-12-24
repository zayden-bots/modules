use jellyfin::JellyfinModule;
use serde_json::Value;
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
fn watch_adds_no_fragments() {
    let parts = parts(&[&WatchModule::new(None)]).unwrap();
    assert_eq!(paths(&parts), Vec::<String>::new());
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
        "recommend",
        "party"
    ]);
    assert!(parts.autocompletes.contains_key("watch"));
}

#[test]
fn the_jellyfin_group_holds_only_guess() {
    let parts =
        parts(&[&JellyfinModule::new(None), &WatchModule::new(None)]).unwrap();
    assert_eq!(paths(&parts), ["play jellyfin guess"]);

    let commands = assemble(&parts.fragments, |module| module == "jellyfin");
    assert_eq!(check_limits(&commands), Ok(()));
    let json = serde_json::to_value(&commands).unwrap();
    assert_eq!(json.as_array().unwrap().len(), 1);
    assert_eq!(option_names(&json[0]).unwrap(), ["jellyfin"]);
    assert_eq!(option_names(&json[0]["options"][0]).unwrap(), ["guess"]);

    assert!(assemble(&parts.fragments, |_| false).is_empty());
}
