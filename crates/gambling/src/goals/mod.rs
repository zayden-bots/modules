mod activity;
mod definitions;
mod draw;
mod manager;
pub(crate) mod notice;

pub use activity::GoalsActivity;
pub(crate) use activity::keep_state;
pub use definitions::{GOAL_REGISTRY, GoalDefinition, GoalRegistry};
pub use draw::Draw;
pub use manager::{Advance, GoalNotice, GoalsManager};
