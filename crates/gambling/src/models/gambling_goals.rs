use sqlx::FromRow;
use zayden_core::FormatNum;

use crate::goals::GOAL_REGISTRY;

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct GamblingGoalsRow {
    pub id: i32,
    pub goal_id: String,
    pub progress: i64,
    pub target: i64,
}

impl GamblingGoalsRow {
    pub fn update_progress(&mut self, value: i64) {
        self.progress = self.progress.saturating_add(value).min(self.target);
    }

    pub const fn reset_progress(&mut self) {
        self.progress = 0;
    }

    pub const fn set_completed(&mut self) {
        self.progress = self.target;
    }

    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.progress == self.target
    }

    #[must_use]
    pub fn title(&self) -> String {
        GOAL_REGISTRY.get_definition(&self.goal_id).map_or_else(
            || self.goal_id.clone(),
            |goal| (goal.description)(self.target),
        )
    }

    #[must_use]
    pub fn description(&self) -> String {
        let title = self.title();

        let progress_str = self.progress.format();
        let target_str = self.target.format();

        if self.is_complete() {
            format!("~~**{title}**~~\nProgress: Done 🟢")
        } else {
            format!("**{title}**\nProgress: `{progress_str}/{target_str}`")
        }
    }
}
