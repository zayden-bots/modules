pub mod animal;
pub mod board_svg;
pub mod chess;
mod commands;
mod cron;
pub mod custom_id;
mod discord;
pub mod error;
pub mod fen;
mod fetch;
pub mod freegames;
pub mod links;
pub mod settings;
pub mod state;

pub use commands::can_manage;
pub use discord::DiscoverModule;
pub use error::{DiscoverError, FenError, FetchError, Result};
