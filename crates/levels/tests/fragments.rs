use contracts::umbrella::ME;
use levels::LevelsModule;
use serde_json::Value;
use serenity::all::Permissions;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{
    CommandFragment,
    Module,
    OverlapError,
    RegistryBuilder,
    RegistryParts,
};

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    LevelsModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

fn options(fragment: &dyn CommandFragment) -> serde_json::Result<Vec<String>> {
    let json = serde_json::to_value(fragment.definition())?;
    Ok(json
        .get("options")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|option| option.get("name")?.as_str().map(str::to_owned))
        .collect())
}

#[test]
fn registers_the_me_fragments_and_no_commands() {
    let parts = parts().unwrap();
    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();

    assert_eq!(paths, ["me rank", "me xp"]);
    assert!(parts.commands.is_empty());
}

#[test]
fn fragments_are_ungated_subcommands_with_the_old_options() {
    let parts = parts().unwrap();
    let expected: [&[&str]; 2] =
        [&["user", "global", "ephemeral"], &["global", "ephemeral"]];

    for (fragment, names) in parts.fragments.iter().zip(expected) {
        let json: Value = serde_json::to_value(fragment.definition()).unwrap();

        assert_eq!(fragment.umbrella(), &ME);
        assert_eq!(fragment.module(), None);
        assert_eq!(fragment.metadata().required_perms, Permissions::empty());
        assert_eq!(fragment.metadata().cooldown, None);
        assert_eq!(json["type"], 1);
        assert_eq!(options(&**fragment).unwrap(), names);
    }
}

#[test]
fn assembled_command_fits_discords_limits() {
    let commands = assemble(&parts().unwrap().fragments, |_| true);

    assert_eq!(commands.len(), 1);
    assert_eq!(check_limits(&commands), Ok(()));
}

#[test]
fn old_leaderboard_buttons_are_gone() {
    let parts = parts().unwrap();
    for id in ["levels_previous", "levels_user", "levels_next"] {
        assert!(parts.components.lookup(id).is_none(), "{id}");
    }
}
