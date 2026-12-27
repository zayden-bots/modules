mod interest;
mod listings;
mod moderation;
mod trades;

pub use interest::{Interest, interest};
pub use listings::{
    Begun,
    CloseReason,
    Edited,
    Listing,
    STUCK,
    Status,
    Submit,
    abandon,
    begin,
    by_thread,
    close,
    close_all,
    draft,
    edit,
    edit_draft,
    edit_form,
    forum,
    get,
    live_of,
    opened,
    posts_today,
    purge,
    stuck,
    threads,
};
pub use moderation::{Enforced, enforce, restricted};
pub use trades::{
    Answer,
    Named,
    Settled,
    Trade,
    TradeStatus,
    VoidOrder,
    Voided,
    answer,
    has_waiting,
    hold,
    lapse,
    name_partner,
    overdue,
    remind,
    trade,
    void,
    waiting_for,
};

fn stored<T>(value: Option<T>, column: &'static str) -> sqlx::Result<T> {
    value.ok_or_else(|| {
        sqlx::Error::Decode(format!("unknown value in {column}").into())
    })
}
