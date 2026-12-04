use arcade::{ArcadeModule, can_manage};
use serenity::all::Permissions;
use zayden_core::{Cooldown, CooldownScope, Module, RegistryBuilder};

const NAMES: [&str; 4] = ["hangman", "scramble", "arcade", "arcade-config"];

fn parts() -> Result<zayden_core::RegistryParts, zayden_core::OverlapError> {
    let mut builder = RegistryBuilder::new();
    ArcadeModule::new().register(&mut builder)?;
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
        assert_eq!(command.module(), Some("arcade"));
        let json = serde_json::to_value(command.definition()).unwrap();
        assert_eq!(json["name"], name.as_ref());
        assert_eq!(json["contexts"], serde_json::json!([0]), "{name}");
    }
}

#[test]
fn config_is_manager_gated() {
    let parts = parts().unwrap();
    let json =
        serde_json::to_value(parts.commands["arcade-config"].definition()).unwrap();
    assert_eq!(json["default_member_permissions"], "32");
    let names: Vec<&str> = json["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| option["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, [
        "pie-add",
        "pie-remove",
        "pie-rate",
        "counting",
        "counting-off",
        "show"
    ]);
}

#[test]
fn cooldowns() {
    let parts = parts().unwrap();
    assert_eq!(
        parts.commands["hangman"].metadata().cooldown,
        Some(Cooldown::new(
            std::time::Duration::from_secs(5),
            CooldownScope::GuildUser
        ))
    );
    assert_eq!(
        parts.commands["scramble"].metadata().cooldown,
        Some(Cooldown::new(
            std::time::Duration::from_secs(10),
            CooldownScope::Channel
        ))
    );
    assert_eq!(parts.commands["arcade"].metadata().cooldown, None);
}

#[test]
fn module_declares_task_kinds() {
    let module = ArcadeModule::new();
    assert_eq!(module.id(), "arcade");
    assert_eq!(module.task_kinds(), arcade::tasks::KINDS);
}

#[test]
fn can_manage_needs_manage_guild_or_admin() {
    assert!(!can_manage(None));
    assert!(!can_manage(Some(Permissions::SEND_MESSAGES)));
    assert!(can_manage(Some(Permissions::MANAGE_GUILD)));
    assert!(can_manage(Some(Permissions::ADMINISTRATOR)));
}
