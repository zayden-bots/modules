use std::time::Duration;

use arcade::ArcadeModule;
use contracts::umbrella::{ADMIN, PLAY};
use serde_json::Value;
use serenity::all::Permissions;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{
    CommandFragment,
    Cooldown,
    CooldownScope,
    Module,
    OverlapError,
    RegistryBuilder,
    RegistryParts,
};

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    ArcadeModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

fn fragment<'a>(
    parts: &'a RegistryParts,
    path: &str,
) -> Option<&'a dyn CommandFragment> {
    parts
        .fragments
        .iter()
        .map(|fragment| &**fragment)
        .find(|fragment| fragment_path(*fragment) == path)
}

#[test]
fn registers_exactly_the_fragments() {
    let parts = parts().unwrap();
    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();

    assert_eq!(paths, [
        "play arcade hangman",
        "play arcade scramble",
        "admin arcade"
    ]);
    assert!(parts.commands.is_empty());
}

#[test]
fn fragments_belong_to_the_module_and_their_umbrella() {
    let parts = parts().unwrap();
    for (path, umbrella) in [
        ("play arcade hangman", &PLAY),
        ("play arcade scramble", &PLAY),
        ("admin arcade", &ADMIN),
    ] {
        let fragment = fragment(&parts, path).unwrap();
        assert_eq!(fragment.umbrella(), umbrella, "{path}");
        assert_eq!(fragment.module(), Some("arcade"), "{path}");
    }
}

#[test]
fn config_is_a_manager_gated_group() {
    let parts = parts().unwrap();
    let config = fragment(&parts, "admin arcade").unwrap();
    let json: Value = serde_json::to_value(config.definition()).unwrap();
    let names: Vec<_> = json["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| option["name"].as_str().unwrap())
        .collect();

    assert_eq!(json["type"], 2);
    assert_eq!(names, ["pie-add", "pie-remove", "pie-rate", "show"]);
    assert_eq!(config.metadata().required_perms, Permissions::MANAGE_GUILD);
}

#[test]
fn cooldowns() {
    let parts = parts().unwrap();
    let cooldown = |path| fragment(&parts, path).unwrap().metadata().cooldown;

    assert_eq!(
        cooldown("play arcade hangman"),
        Some(Cooldown::new(Duration::from_secs(5), CooldownScope::GuildUser))
    );
    assert_eq!(
        cooldown("play arcade scramble"),
        Some(Cooldown::new(Duration::from_secs(10), CooldownScope::Channel))
    );
    assert_eq!(cooldown("admin arcade"), None);
}

#[test]
fn assembled_commands_fit_discords_limits() {
    let commands = assemble(&parts().unwrap().fragments, |_| true);

    assert_eq!(commands.len(), 2);
    assert_eq!(check_limits(&commands), Ok(()));
}

#[test]
fn module_declares_task_kinds() {
    let module = ArcadeModule::new();
    assert_eq!(module.id(), "arcade");
    assert_eq!(module.task_kinds(), arcade::tasks::KINDS);
}
