use contracts::umbrella::ADMIN;
use reaction_roles::ReactionRolesModule;
use serde_json::Value;
use serenity::all::Permissions;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{Module, OverlapError, RegistryBuilder, RegistryParts};

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    ReactionRolesModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

fn names(json: &Value) -> Vec<&str> {
    json["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| option["name"].as_str())
        .collect()
}

#[test]
fn registers_exactly_the_fragment() {
    let parts = parts().unwrap();
    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();

    assert_eq!(paths, ["admin roles"]);
    assert!(parts.commands.is_empty());
}

#[test]
fn roles_is_a_manage_roles_group() {
    let parts = parts().unwrap();
    for fragment in &parts.fragments {
        let metadata = fragment.metadata();
        assert_eq!(fragment.umbrella(), &ADMIN);
        assert_eq!(fragment.module(), None);
        assert_eq!(metadata.required_perms, Permissions::MANAGE_ROLES);
        assert_eq!(metadata.cooldown, None);

        let json: Value = serde_json::to_value(fragment.definition()).unwrap();
        assert_eq!(json["type"], 2);
        assert_eq!(names(&json), ["add"]);
        assert_eq!(names(&json["options"][0]), [
            "emoji",
            "role",
            "channel",
            "message_id"
        ]);
    }
}

#[test]
fn assembled_command_fits_discords_limits() {
    let commands = assemble(&parts().unwrap().fragments, |_| true);

    assert_eq!(commands.len(), 1);
    assert_eq!(check_limits(&commands), Ok(()));
}
