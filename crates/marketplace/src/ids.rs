pub const NEW: &str = "market_new:";
pub const DETAILS: &str = "market_details:";
/// Opens step 2, and is the id of that form.
pub const MEDIA: &str = "market_media:";
pub const ACCESS: &str = "market_access";
pub const MINE: &str = "market_mine";
/// Picks one of the member's own posts.
pub const PICK: &str = "market_pick";
/// Picks a trade that waits for the member.
pub const WAITING: &str = "market_waiting";

pub const INTERESTED: &str = "market_interested";
pub const HISTORY: &str = "market_history";
pub const REPORT: &str = "market_report";
pub const MANAGE: &str = "market_manage";

pub const EDIT: &str = "market_edit:";
pub const SOLD: &str = "market_sold:";
pub const CLOSE: &str = "market_close:";
pub const RENEW: &str = "market_renew:";
pub const CONFIRM: &str = "market_confirm:";
pub const NOT_ME: &str = "market_not_me:";

/// Ends the id of an Edit button that opens the form as it was last sent.
pub const FIX: &str = ":fix";
/// Ends the id of the button that closes a post for good.
pub const SURE: &str = ":sure";

#[must_use]
pub fn number(custom_id: &str) -> Option<i64> {
    custom_id.split(':').nth(1)?.parse().ok()
}

#[must_use]
pub fn argument(custom_id: &str) -> &str {
    custom_id.split_once(':').map_or("", |(_, argument)| argument)
}
