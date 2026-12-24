pub mod attachment;
pub mod commands;
pub mod cooldown;
mod discord;
pub use discord::GreetingsModule;
pub mod error;
pub mod images;
pub mod kind;
pub mod settings;
pub mod variables;

pub use commands::{register, reply, run};
pub use cooldown::{COOLDOWNS, CooldownState, Verdict};
pub use error::{GreetingsError, Result};
pub use images::{GreetingImage, MAX_URL_LEN, validate_url};
pub use kind::GreetingKind;
pub use serenity::all::GuildId;
pub use settings::{
    GreetingsConfig,
    GreetingsSettings,
    GreetingsStore,
    MAX_MESSAGE_LEN,
    parse_cooldown,
    render,
};
pub use variables::{VARIABLES, Values, compose};
pub use zayden_app::config::{Cooldowns, GreetingsSettingsRow};
