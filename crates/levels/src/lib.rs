mod award;
pub mod blocked;
mod board;
pub mod commands;
pub mod common;
pub mod components;
mod discord;
pub mod error;
pub use award::{Award, award_message};
pub use board::LevelsBoards;
pub use commands::{Rank, Xp};
pub use common::levels::LeaderboardScope;
pub use components::LevelsCustomId;
pub use contracts::levels::{level_for_total, level_up_xp};
pub use discord::LevelsModule;
pub use error::{LevelsError, Result};

pub mod message_create;
pub use message_create::message_create;

pub mod manager;
pub use manager::{
    GuildLevelRow,
    LeaderboardRow,
    LevelUp,
    LevelsRow,
    MessageXp,
    RankRow,
    XpRow,
};

pub struct Levels;
