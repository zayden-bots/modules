use contracts::umbrella::MODERATOR;
use moderation::{ModerationModule, REASON_MAX_CHARS};
use serde_json::Value;
use serenity::all::Permissions;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{EventKind, Module, OverlapError, RegistryBuilder, RegistryParts};

const PATHS: [&str; 4] = [
    "moderator infraction",
    "moderator logs",
    "moderator restrict",
    "moderator rules",
];

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    ModerationModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

fn definition(parts: &RegistryParts, path: &str) -> Option<Value> {
    let fragment = parts
        .fragments
        .iter()
        .find(|fragment| fragment_path(&***fragment) == path)?;
    serde_json::to_value(fragment.definition()).ok()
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
fn registers_exactly_the_fragments() {
    let parts = parts().unwrap();
    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();

    assert_eq!(paths, PATHS);
    assert!(parts.commands.is_empty());
}

#[test]
fn the_log_pager_is_part_of_the_module() {
    let parts = parts().unwrap();

    let pager = parts.components.lookup("modlogs:1:7:r:2").unwrap();
    assert_eq!(pager.module(), Some("moderation"));
    assert!(parts.components.lookup("modlog").is_none());
}

#[test]
fn fragments_are_moderator_commands() {
    for fragment in &parts().unwrap().fragments {
        let path = fragment_path(&**fragment);
        let metadata = fragment.metadata();

        assert_eq!(fragment.umbrella(), &MODERATOR, "{path}");
        assert_eq!(fragment.module(), Some("moderation"), "{path}");
        assert_eq!(metadata.required_perms, Permissions::MODERATE_MEMBERS, "{path}");
        assert_eq!(metadata.cooldown, None, "{path}");
    }
}

#[test]
fn options_are_kept() {
    let parts = parts().unwrap();
    let infraction = definition(&parts, "moderator infraction").unwrap();
    let logs = definition(&parts, "moderator logs").unwrap();
    let restrict = definition(&parts, "moderator restrict").unwrap();
    let rules = definition(&parts, "moderator rules").unwrap();

    assert_eq!(names(&infraction), ["user", "points", "reason"]);
    assert_eq!(infraction["options"][2]["max_length"], REASON_MAX_CHARS);
    assert_eq!(names(&logs), ["user", "filter"]);
    assert_eq!(restrict["type"], 2);
    assert_eq!(names(&restrict), ["add", "remove", "list"]);
    let add = &restrict["options"][0];
    assert_eq!(names(add), ["user", "action", "days", "reason"]);
    assert_eq!(add["options"][3]["max_length"], REASON_MAX_CHARS);
    assert_eq!(rules["type"], 2);
    assert_eq!(names(&rules), [
        "config", "add", "edit", "remove", "reorder", "list", "post"
    ]);
}

#[test]
fn assembled_command_fits_discords_limits() {
    let commands = assemble(&parts().unwrap().fragments, |_| true);

    assert_eq!(commands.len(), 1);
    assert_eq!(check_limits(&commands), Ok(()));
}

#[test]
fn listens_for_lifted_bans() {
    assert_eq!(ModerationModule::new().events(), [
        EventKind::AuditLogEntry,
        EventKind::GuildCreate
    ]);
}
