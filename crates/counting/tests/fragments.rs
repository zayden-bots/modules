use std::time::Duration;

use counting::CountingModule;
use serde_json::Value;
use serenity::all::Permissions;
use zayden_core::{
    Cooldown,
    CooldownScope,
    Module,
    OverlapError,
    RegistryBuilder,
    RegistryParts,
};

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    CountingModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

fn option_names(definition: &Value) -> Option<Vec<&str>> {
    definition
        .get("options")?
        .as_array()?
        .iter()
        .map(|option| option.get("name")?.as_str())
        .collect()
}

#[test]
fn both_commands_stay_top_level() {
    let parts = parts().unwrap();
    let mut names: Vec<&str> = parts.commands.keys().map(AsRef::as_ref).collect();
    names.sort_unstable();

    assert_eq!(names, ["counting", "counting-config"]);
    assert!(parts.fragments.is_empty());
    for command in parts.commands.values() {
        assert_eq!(command.module(), Some("counting"));
        assert_eq!(command.metadata().required_perms, Permissions::empty());
    }
}

#[test]
fn counting_keeps_every_subcommand_but_the_leaderboard() {
    let parts = parts().unwrap();
    let counting = &parts.commands["counting"];
    let json = serde_json::to_value(counting.definition()).unwrap();

    assert_eq!(option_names(&json).unwrap(), [
        "stats", "server", "next", "saves", "notify"
    ]);
    assert_eq!(
        counting.metadata().cooldown,
        Some(Cooldown::new(Duration::from_secs(3), CooldownScope::GuildUser))
    );
}

#[test]
fn old_leaderboard_buttons_are_gone() {
    let parts = parts().unwrap();
    for id in ["counting:lb:u:a:0000000000000000:1:n", "counting:glb:u:a:1:n"] {
        assert!(parts.components.lookup(id).is_none(), "{id}");
    }
}
