pub mod autocomplete;
pub mod commands;
pub mod components;
mod discord;
pub mod discovery;
pub mod embeds;
pub mod error;
pub mod events;
mod gathering;
pub mod party;
mod worker;

pub use commands::Watch;
pub use discord::WatchModule;
pub use error::{Result, WatchError};
pub use gathering::WatchParties;
pub use party::JellyfinPartyReaperCron;
pub use worker::WatchWorker;
