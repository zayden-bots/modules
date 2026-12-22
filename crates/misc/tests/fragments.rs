use contracts::umbrella::FUN;
use misc::MiscModule;
use serde_json::Value;
use serenity::all::Permissions;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{Module, OverlapError, RegistryBuilder, RegistryParts};

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    MiscModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

#[test]
fn registers_fun_random_and_keeps_custom_msg_top_level() {
    let parts = parts().unwrap();
    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();
    let commands: Vec<_> = parts.commands.keys().collect();

    assert_eq!(paths, ["fun random"]);
    assert_eq!(commands, ["custom_msg"]);
}

#[test]
fn random_takes_twenty_five_options_of_which_two_are_required() {
    let parts = parts().unwrap();
    let random = parts.fragments.first().unwrap();
    let json: Value = serde_json::to_value(random.definition()).unwrap();
    let options = json["options"].as_array().unwrap();

    assert_eq!(random.umbrella(), &FUN);
    assert_eq!(random.module(), Some("misc"));
    assert_eq!(random.metadata().required_perms, Permissions::empty());
    assert_eq!(random.metadata().cooldown, None);
    assert_eq!(json["description"], "Pick one of up to 25 options.");
    assert_eq!(options.len(), 25);
    for (option, number) in options.iter().zip(1..) {
        assert_eq!(option["name"], number.to_string());
        assert_eq!(option["description"], format!("Option {number}"));
        assert_eq!(option["type"], 3);
        assert_eq!(option["required"].as_bool().unwrap_or(false), number <= 2);
    }
}

#[test]
fn assembled_command_fits_discords_limits() {
    let commands = assemble(&parts().unwrap().fragments, |_| true);

    assert_eq!(commands.len(), 1);
    assert_eq!(check_limits(&commands), Ok(()));
}
