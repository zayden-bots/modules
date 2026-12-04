use std::time::Duration;

use gambling::GamblingModule;
use zayden_core::cooldown::CooldownPeriod;
use zayden_core::{CooldownScope, Module, RegistryBuilder};

const GAMES: [&str; 6] =
    ["blackjack", "coinflip", "higherorlower", "roll", "rps", "tictactoe"];

fn parts() -> Result<zayden_core::RegistryParts, zayden_core::OverlapError> {
    let mut builder = RegistryBuilder::new();
    GamblingModule::new().register(&mut builder)?;
    Ok(builder.into_parts())
}

#[test]
fn games_share_one_cooldown_bucket() {
    let parts = parts().unwrap();
    for name in GAMES {
        let command = parts.commands.get(name).unwrap();
        let cooldown = command.metadata().cooldown.unwrap();
        assert_eq!(cooldown.period, CooldownPeriod::Fixed(Duration::from_secs(5)));
        assert_eq!(cooldown.scope, CooldownScope::User);
        assert_eq!(cooldown.bucket, Some("gambling:games"), "{name}");
        assert_eq!(cooldown.message, Some("You are on a game cooldown."));
    }
}

#[test]
fn only_the_games_have_a_cooldown() {
    let parts = parts().unwrap();
    for (name, command) in &parts.commands {
        assert_eq!(
            command.metadata().cooldown.is_some(),
            GAMES.contains(&&**name),
            "{name}"
        );
    }
}
