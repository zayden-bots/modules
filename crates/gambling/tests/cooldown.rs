use std::time::Duration;

use gambling::GamblingModule;
use zayden_core::cooldown::CooldownPeriod;
use zayden_core::fragment::fragment_path;
use zayden_core::{CooldownScope, Module, RegistryBuilder};

const GAMES: [&str; 6] = [
    "play casino blackjack",
    "play casino coinflip",
    "play casino roll",
    "play casino rps",
    "play casino higherorlower",
    "play casino tictactoe",
];

fn parts() -> Result<zayden_core::RegistryParts, zayden_core::OverlapError> {
    let mut builder = RegistryBuilder::new();
    GamblingModule.register(&mut builder)?;
    Ok(builder.into_parts())
}

#[test]
fn only_the_games_share_a_cooldown_bucket() {
    let parts = parts().unwrap();
    let mut games = Vec::new();
    for fragment in &parts.fragments {
        let Some(cooldown) = fragment.metadata().cooldown else { continue };
        let path = fragment_path(&**fragment);
        assert_eq!(cooldown.period, CooldownPeriod::Fixed(Duration::from_secs(5)));
        assert_eq!(cooldown.scope, CooldownScope::User);
        assert_eq!(cooldown.bucket, Some("gambling:games"), "{path}");
        assert_eq!(cooldown.message, Some("You are on a game cooldown."));
        assert!(!cooldown.release_on_error, "{path}");
        games.push(path);
    }

    assert_eq!(games, GAMES);
    assert!(parts.commands.values().all(|c| c.metadata().cooldown.is_none()));
}
