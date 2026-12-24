use contracts::umbrella::ME;
use profile::ProfileModule;
use serde_json::Value;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{Module, OverlapError, RegistryBuilder, RegistryParts};

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    ProfileModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

#[test]
fn registers_me_profile_and_me_privacy() {
    let parts = parts().unwrap();

    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();

    assert_eq!(paths, ["me profile", "me privacy"]);
    for fragment in &parts.fragments {
        assert_eq!(fragment.umbrella(), &ME);
        assert_eq!(fragment.module(), None);
    }
    assert_eq!(check_limits(&assemble(&parts.fragments, |_| true)), Ok(()));
}

#[test]
fn profile_takes_an_optional_member_and_private() {
    let parts = parts().unwrap();
    let json: Value = serde_json::to_value(parts.fragments[0].definition()).unwrap();

    let options: Vec<_> = json["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| {
            (option["name"].as_str().unwrap(), option["type"].as_u64().unwrap())
        })
        .collect();

    assert_eq!(options, [("user", 6), ("private", 5)]);
    assert!(!json.to_string().contains(r#""required":true"#));
}
