use std::sync::Arc;

use accounts::AccountsModule;
use accounts::commands::{LinkCommand, UnlinkCommand};
use contracts::umbrella::ME;
use serde_json::Value;
use serenity::all::Permissions;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{Module, OverlapError, RegistryBuilder, RegistryParts};

fn names(command: &Value) -> Vec<&str> {
    command.get("options").and_then(Value::as_array).map_or_else(
        Vec::new,
        |options| {
            options
                .iter()
                .filter_map(|option| option.get("name").and_then(Value::as_str))
                .collect()
        },
    )
}

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    AccountsModule::new(Arc::from("https://dash.test")).register(&mut builder)?;
    Ok(builder.into_parts())
}

#[test]
fn registers_me_links_and_keeps_link_and_unlink_top_level() {
    let parts = parts().unwrap();
    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();
    let mut commands: Vec<_> = parts.commands.keys().collect();
    commands.sort_unstable();

    assert_eq!(paths, ["me links"]);
    assert_eq!(commands, ["link", "unlink"]);
}

#[test]
fn me_links_is_an_ungated_subcommand() {
    let parts = parts().unwrap();
    let links = parts.fragments.first().unwrap();
    let json: Value = serde_json::to_value(links.definition()).unwrap();

    assert_eq!(links.umbrella(), &ME);
    assert_eq!(links.module(), None);
    assert_eq!(links.metadata().required_perms, Permissions::empty());
    assert_eq!(links.metadata().cooldown, None);
    assert_eq!(json["type"], 1);
    assert_eq!(json["description"], "Your linked accounts.");
    assert_eq!(names(&json), Vec::<&str>::new());

    let commands = assemble(&parts.fragments, |_| true);
    assert_eq!(commands.len(), 1);
    assert_eq!(check_limits(&commands), Ok(()));
}

#[test]
fn link_registers_steam_only() {
    let command = serde_json::to_value(LinkCommand::register()).unwrap();

    assert_eq!(command.get("name").and_then(Value::as_str), Some("link"));
    assert_eq!(names(&command), ["steam"]);
}

#[test]
fn unlink_registers_steam() {
    let command = serde_json::to_value(UnlinkCommand::register()).unwrap();

    assert_eq!(command.get("name").and_then(Value::as_str), Some("unlink"));
    assert_eq!(names(&command), ["steam"]);
}
