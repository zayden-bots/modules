mod expiry;
mod interest;
mod listings;
mod media;
mod moderation;
mod prices;
mod replies;
mod trades;

pub use expiry::{
    Due,
    Renewal,
    asked,
    due,
    expire,
    hold_posts,
    renew,
    renewal,
    wrote,
};
pub use interest::{Interest, interest, is_interested};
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
pub use media::{remember, reused};
pub use moderation::{Enforced, enforce, restricted};
pub use prices::{Behind, behind, heard, told};
pub use replies::{Reachable, reachable, screened};
pub use trades::{
    Answer,
    Named,
    Settled,
    Side,
    Trade,
    TradeStatus,
    VoidOrder,
    Voided,
    answer,
    claim,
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
