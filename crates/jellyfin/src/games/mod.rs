pub mod question;
pub mod reaper;
pub mod round;
pub mod score;
pub mod source;

pub use reaper::JellyfinGameRoundReaperCron;
pub use round::{NewRound, RoundRow};
pub use score::{Play, ScoreRow};

/// The value stored in `jellyfin_game_rounds.game`.
pub const GUESS: &str = "guess";
