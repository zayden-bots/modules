mod commands;
pub mod custom_id;
mod discord;
pub mod error;
pub mod game;
pub mod hangman;
pub mod leaderboard;
pub mod pie;
pub mod scores;
pub mod scramble;
mod screen;
pub mod settings;
pub mod state;
pub mod tasks;
pub mod words;

pub use discord::ArcadeModule;
pub use error::{ArcadeError, Result};
pub use game::Game;
