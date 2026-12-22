use contracts::umbrella::ADMIN;
use serde_json::Value;
use serenity::all::Permissions;
use verify::VerifyModule;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{Module, OverlapError, RegistryBuilder, RegistryParts};

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    VerifyModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

#[test]
fn registers_exactly_the_fragments() {
    let parts = parts().unwrap();
    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();

    assert_eq!(paths, ["admin verify panel", "admin verify manual"]);
    assert!(parts.commands.is_empty());
}

#[test]
fn fragments_are_administrator_only() {
    for fragment in &parts().unwrap().fragments {
        let path = fragment_path(&**fragment);
        let metadata = fragment.metadata();

        assert_eq!(fragment.umbrella(), &ADMIN, "{path}");
        assert_eq!(fragment.group(), Some("verify"), "{path}");
        assert_eq!(fragment.module(), None, "{path}");
        assert_eq!(metadata.required_perms, Permissions::ADMINISTRATOR, "{path}");
        assert_eq!(metadata.cooldown, None, "{path}");
    }
}

#[test]
fn manual_takes_one_required_user() {
    let parts = parts().unwrap();
    let definitions: Vec<Value> = parts
        .fragments
        .iter()
        .map(|fragment| serde_json::to_value(fragment.definition()).unwrap())
        .collect();
    let options = |index: usize| {
        definitions.get(index).and_then(|json| json["options"].as_array())
    };

    assert_eq!(options(0).map(Vec::len), Some(0));
    assert_eq!(options(1).map(Vec::len), Some(1));
    let user = options(1).and_then(|options| options.first()).unwrap();
    assert_eq!(user["type"], 6);
    assert_eq!(user["name"], "user");
    assert_eq!(user["required"], true);
}

#[test]
fn the_verify_button_is_still_handled() {
    let parts = parts().unwrap();
    let component = parts.components.lookup("verify").unwrap();
    assert_eq!(component.module(), Some("verify"));
}

#[test]
fn assembled_command_fits_discords_limits() {
    let commands = assemble(&parts().unwrap().fragments, |_| true);

    assert_eq!(commands.len(), 1);
    assert_eq!(check_limits(&commands), Ok(()));
}
