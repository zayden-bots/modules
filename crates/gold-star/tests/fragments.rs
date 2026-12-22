use contracts::umbrella::ME;
use gold_star::GoldStarModule;
use serde_json::Value;
use serenity::all::Permissions;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{Module, OverlapError, RegistryBuilder, RegistryParts};

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    GoldStarModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

#[test]
fn registers_me_stars_and_keeps_give_star_top_level() {
    let parts = parts().unwrap();
    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();
    let commands: Vec<_> = parts.commands.keys().collect();

    assert_eq!(paths, ["me stars"]);
    assert_eq!(commands, ["give_star"]);
}

#[test]
fn me_stars_is_an_ungated_subcommand() {
    let parts = parts().unwrap();
    let stars = parts.fragments.first().unwrap();
    let json: Value = serde_json::to_value(stars.definition()).unwrap();

    assert_eq!(stars.umbrella(), &ME);
    assert_eq!(stars.module(), None);
    assert_eq!(stars.metadata().required_perms, Permissions::empty());
    assert_eq!(stars.metadata().cooldown, None);
    assert_eq!(json["type"], 1);
    assert_eq!(json["description"], "Get the number of stars a user has.");
    assert_eq!(json["options"][0]["name"], "user");
}

#[test]
fn assembled_command_fits_discords_limits() {
    let commands = assemble(&parts().unwrap().fragments, |_| true);

    assert_eq!(commands.len(), 1);
    assert_eq!(check_limits(&commands), Ok(()));
}
