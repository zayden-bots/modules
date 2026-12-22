use contracts::umbrella::ADMIN;
use honeypot::HoneypotModule;
use serde_json::Value;
use serenity::all::Permissions;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{Module, OverlapError, RegistryBuilder, RegistryParts};

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    HoneypotModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

#[test]
fn registers_exactly_the_fragment() {
    let parts = parts().unwrap();
    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();

    assert_eq!(paths, ["admin honeypot"]);
    assert!(parts.commands.is_empty());
}

#[test]
fn config_is_a_manager_gated_group() {
    let parts = parts().unwrap();
    for fragment in &parts.fragments {
        let metadata = fragment.metadata();
        assert_eq!(fragment.umbrella(), &ADMIN);
        assert_eq!(fragment.module(), Some("honeypot"));
        assert_eq!(metadata.required_perms, Permissions::MANAGE_GUILD);
        assert_eq!(metadata.cooldown, None);

        let json: Value = serde_json::to_value(fragment.definition()).unwrap();
        let names: Vec<_> = json["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|option| option["name"].as_str().unwrap())
            .collect();
        assert_eq!(json["type"], 2);
        assert_eq!(names, ["set", "disable", "status"]);
    }
}

#[test]
fn assembled_command_fits_discords_limits() {
    let commands = assemble(&parts().unwrap().fragments, |_| true);

    assert_eq!(commands.len(), 1);
    assert_eq!(check_limits(&commands), Ok(()));
}
