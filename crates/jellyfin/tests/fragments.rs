use contracts::umbrella::PLAY;
use jellyfin::{JellyfinError, JellyfinModule, RuntimeHandle};
use serde_json::Value;
use serenity::all::Permissions;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{Module, OverlapError, RegistryBuilder, RegistryParts};

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    JellyfinModule::new(None).register(&mut builder)?;
    Ok(builder.into_parts())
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
fn guess_is_the_only_fragment() {
    let parts = parts().unwrap();
    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();
    assert_eq!(paths, ["play jellyfin guess"]);

    let guess = &parts.fragments[0];
    assert_eq!(guess.umbrella(), &PLAY);
    assert_eq!(guess.module(), Some("jellyfin"));
    assert_eq!(guess.metadata().required_perms, Permissions::empty());
    assert_eq!(guess.metadata().cooldown, None);
}

#[test]
fn guess_keeps_its_options() {
    let parts = parts().unwrap();
    let json = serde_json::to_value(parts.fragments[0].definition()).unwrap();

    assert_eq!(json["type"], 1);
    assert_eq!(
        json["description"],
        "Guess the film from a poster or a redacted plot"
    );
    assert_eq!(option_names(&json).unwrap(), ["mode", "difficulty"]);
    assert_eq!(json["options"][0]["required"], true);
    assert_eq!(json["options"][0]["choices"].as_array().unwrap().len(), 2);
    assert_eq!(json["options"][1]["choices"].as_array().unwrap().len(), 3);
}

#[test]
fn the_command_keeps_the_other_subcommands() {
    let parts = parts().unwrap();
    let names: Vec<_> =
        parts.commands.keys().map(AsRef::as_ref).collect::<Vec<&str>>();
    assert_eq!(names, ["jellyfin"]);
    assert_eq!(parts.commands["jellyfin"].module(), Some("jellyfin"));

    let json =
        serde_json::to_value(parts.commands["jellyfin"].definition()).unwrap();
    assert_eq!(option_names(&json).unwrap(), [
        "link",
        "unlink",
        "about",
        "request",
        "gaps",
        "letterboxd",
        "serializd"
    ]);
    assert!(parts.autocompletes.contains_key("jellyfin"));
}

#[test]
fn the_assembled_command_fits_discords_limits() {
    let commands = assemble(&parts().unwrap().fragments, |_| true);

    assert_eq!(commands.len(), 1);
    assert_eq!(check_limits(&commands), Ok(()));
}

#[test]
fn an_unconfigured_runtime_is_a_user_facing_error() {
    let error = RuntimeHandle::new(None).get().unwrap_err();

    let expected = JellyfinError::NotConfigured.to_string();
    assert_eq!(error.user_message(), Some(expected.as_str()));
}
