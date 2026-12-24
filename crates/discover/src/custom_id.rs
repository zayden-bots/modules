use crate::chess::valid_id;

pub const PREFIX: &str = "discover:";

#[must_use]
pub fn solution(puzzle_id: &str) -> String {
    format!("{PREFIX}sol:{puzzle_id}")
}

#[must_use]
pub fn parse_solution(custom_id: &str) -> Option<&str> {
    custom_id.strip_prefix(PREFIX)?.strip_prefix("sol:").filter(|id| valid_id(id))
}

/// Names both the button and the form it opens.
#[must_use]
pub fn solve(puzzle_id: &str) -> String {
    format!("{PREFIX}solve:{puzzle_id}")
}

#[must_use]
pub fn parse_solve(custom_id: &str) -> Option<&str> {
    custom_id.strip_prefix(PREFIX)?.strip_prefix("solve:").filter(|id| valid_id(id))
}
