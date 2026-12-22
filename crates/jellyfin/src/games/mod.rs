pub mod answer;
pub mod question;
pub mod reaper;
pub mod round;
pub mod score;

pub use reaper::JellyfinGameRoundReaperCron;
pub use round::{NewRound, RoundRow};
pub use score::{Play, ScoreRow};

/// The values stored in `jellyfin_game_scores.game`.
pub const GUESS: &str = "guess";
pub const TRIVIA: &str = "trivia";
