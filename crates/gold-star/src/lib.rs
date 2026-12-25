pub mod commands;
mod discord;
pub use discord::GoldStarModule;
pub mod error;
pub mod manager;
mod projection;
pub mod section;

pub use commands::{GiveStar, Stars};
pub use error::GoldStarError;
use error::Result;
pub use manager::GoldStarRow;
pub use projection::GoldStarProjection;
pub use section::GoldStarSection;
