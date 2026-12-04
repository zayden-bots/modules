use std::time::Duration;

use discover::{DiscoverModule, can_manage};
use serenity::all::Permissions;
use zayden_core::{Cooldown, CooldownScope, Module, RegistryBuilder};

const NAMES: [&str; 4] = ["chess", "animal", "freegames", "discover-config"];

fn parts() -> Result<zayden_core::RegistryParts, zayden_core::OverlapError> {
    let mut builder = RegistryBuilder::new();
    DiscoverModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

#[test]
fn registers_exactly_the_commands() {
    let parts = parts().unwrap();
    assert_eq!(parts.commands.len(), NAMES.len());
    for name in NAMES {
        assert!(parts.commands.contains_key(name), "missing {name}");
    }
}

#[test]
fn commands_belong_to_the_module_and_are_guild_only() {
    let parts = parts().unwrap();
    for (name, command) in &parts.commands {
        assert_eq!(command.module(), Some("discover"));
        let json = serde_json::to_value(command.definition()).unwrap();
        assert_eq!(json["name"], name.as_ref());
        assert_eq!(json["contexts"], serde_json::json!([0]), "{name}");
    }
}

#[test]
fn config_is_manager_gated() {
    let parts = parts().unwrap();
    let json = serde_json::to_value(parts.commands["discover-config"].definition())
        .unwrap();
    assert_eq!(json["default_member_permissions"], "32");
    let names: Vec<&str> = json["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| option["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["chess", "chess-off", "freegames", "freegames-off", "show"]);
}

#[test]
fn cooldowns() {
    let parts = parts().unwrap();
    let user =
        |secs| Some(Cooldown::new(Duration::from_secs(secs), CooldownScope::User));
    assert_eq!(parts.commands["chess"].metadata().cooldown, user(10));
    assert_eq!(parts.commands["animal"].metadata().cooldown, user(3));
    assert_eq!(parts.commands["freegames"].metadata().cooldown, user(10));
    assert_eq!(parts.commands["discover-config"].metadata().cooldown, None);
}

#[test]
fn registers_one_prefix_component() {
    let parts = parts().unwrap();
    let component = parts.components.lookup("discover:sol:HEZam").unwrap();
    assert_eq!(component.module(), Some("discover"));
    assert!(parts.components.lookup("arcade:pie").is_none());
    assert_eq!(DiscoverModule::new().id(), "discover");
}

#[test]
fn can_manage_needs_manage_guild_or_admin() {
    assert!(!can_manage(None));
    assert!(!can_manage(Some(Permissions::SEND_MESSAGES)));
    assert!(can_manage(Some(Permissions::MANAGE_GUILD)));
    assert!(can_manage(Some(Permissions::ADMINISTRATOR)));
}
