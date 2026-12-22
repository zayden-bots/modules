use std::collections::HashSet;

use contracts::umbrella::{ECONOMY, ME, PLAY};
use gambling::GamblingModule;
use serde_json::{Value, json};
use serenity::all::Permissions;
use zayden_app::entitlement::Tier;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{
    CommandFragment,
    EventKind,
    Module,
    OverlapError,
    RegistryBuilder,
    RegistryParts,
};

const PATHS: [&str; 18] = [
    "play casino blackjack",
    "play casino coinflip",
    "play casino roll",
    "play casino rps",
    "play casino higherorlower",
    "play casino tictactoe",
    "economy daily",
    "economy work",
    "economy dig",
    "economy mine",
    "economy craft",
    "economy prestige",
    "economy goals",
    "economy gift",
    "economy send",
    "economy lotto",
    "economy inventory",
    "me wallet",
];

fn parts() -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    GamblingModule.register(&mut builder)?;
    builder.check()?;
    Ok(builder.into_parts())
}

fn definition(parts: &RegistryParts, path: &str) -> Option<Value> {
    let fragment: &dyn CommandFragment = parts
        .fragments
        .iter()
        .map(|fragment| &**fragment)
        .find(|fragment| fragment_path(*fragment) == path)?;
    serde_json::to_value(fragment.definition()).ok()
}

/// Every option's name, with a `*` when it is required.
fn options(definition: &Value) -> Vec<String> {
    definition["options"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|option| {
            let required = option["required"] == json!(true);
            format!(
                "{}{}",
                option["name"].as_str().unwrap_or_default(),
                if required { "*" } else { "" }
            )
        })
        .collect()
}

#[test]
fn registers_exactly_the_fragments() {
    let parts = parts().unwrap();
    let paths: Vec<_> =
        parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect();

    assert_eq!(paths, PATHS);
}

#[test]
fn only_shop_stays_top_level() {
    let parts = parts().unwrap();
    let commands: Vec<_> = parts.commands.keys().map(|name| &**name).collect();

    assert_eq!(commands, ["shop"]);
    assert!(parts.autocompletes.is_empty());
}

#[test]
fn fragments_keep_their_module_and_open_access() {
    for fragment in &parts().unwrap().fragments {
        let path = fragment_path(&**fragment);
        let umbrella = match path.split_once(' ') {
            Some(("play", _)) => &PLAY,
            Some(("economy", _)) => &ECONOMY,
            _ => &ME,
        };
        let metadata = fragment.metadata();

        assert_eq!(fragment.umbrella(), umbrella, "{path}");
        assert_eq!(fragment.module(), Some("gambling"), "{path}");
        assert_eq!(metadata.required_perms, Permissions::empty(), "{path}");
        assert_eq!(metadata.required_tier, Tier::Free, "{path}");
    }
}

#[test]
fn options_are_unchanged() {
    let parts = parts().unwrap();
    let expected: [(&str, &[&str]); 18] = [
        ("play casino blackjack", &["bet*"]),
        ("play casino coinflip", &["prediction*", "bet*"]),
        ("play casino roll", &["dice*", "prediction*", "bet*"]),
        ("play casino rps", &["selection*", "bet*"]),
        ("play casino higherorlower", &["bet*"]),
        ("play casino tictactoe", &["size*", "bet*"]),
        ("economy daily", &[]),
        ("economy work", &[]),
        ("economy dig", &[]),
        ("economy mine", &[]),
        ("economy craft", &["type", "amount"]),
        ("economy prestige", &[]),
        ("economy goals", &[]),
        ("economy gift", &["recipient*"]),
        ("economy send", &["recipient*", "amount*"]),
        ("economy lotto", &[]),
        ("economy inventory", &["show", "use"]),
        ("me wallet", &["user"]),
    ];

    for (path, names) in expected {
        let definition = definition(&parts, path).unwrap();
        assert_eq!(options(&definition), names, "{path}");
        let kind = if path == "economy inventory" { 2 } else { 1 };
        assert_eq!(definition["type"], kind, "{path}");
    }
}

#[test]
fn wallet_and_inventory_definitions() {
    let parts = parts().unwrap();
    let wallet = definition(&parts, "me wallet").unwrap();
    let inventory = definition(&parts, "economy inventory").unwrap();

    assert_eq!(wallet["description"], "Your coins, gems and stats.");
    assert_eq!(options(&inventory["options"][1]), ["item*", "amount"]);
}

#[test]
fn assembled_commands_fit_discords_limits() {
    let commands = assemble(&parts().unwrap().fragments, |_| true);

    assert_eq!(commands.len(), 3);
    assert_eq!(check_limits(&commands), Ok(()));
}

#[test]
fn old_leaderboard_buttons_still_resolve() {
    let parts = parts().unwrap();
    for id in ["leaderboard_previous", "leaderboard_user", "leaderboard_next"] {
        let component = parts.components.lookup(id).unwrap();
        assert_eq!(component.module(), Some("gambling"), "{id}");
    }
}

#[test]
fn listens_for_membership_events() {
    let events: HashSet<_> = GamblingModule.events().iter().copied().collect();

    assert_eq!(
        events,
        HashSet::from([
            EventKind::GuildCreate,
            EventKind::GuildMemberAddition,
            EventKind::GuildMemberRemoval,
        ])
    );
}
