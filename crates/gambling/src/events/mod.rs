mod dispatch;

pub use dispatch::Dispatch;
use serenity::all::UserId;

pub enum Event {
    Game(GameEvent),
    ShopPurchase(ShopPurchaseEvent),
    Send(SendEvent),
    Work(UserId),
    /// A correct trivia answer. Like the next two, it has nothing at stake.
    Answer(UserId),
    /// A game won outside the casino.
    Won(UserId),
    Counted(UserId),
}

impl Event {
    #[must_use]
    pub const fn user_id(&self) -> UserId {
        match self {
            Self::Game(event) => event.user_id,
            Self::Work(id)
            | Self::Answer(id)
            | Self::Won(id)
            | Self::Counted(id) => *id,
            Self::Send(event) => event.sender,
            Self::ShopPurchase(event) => event.user_id,
        }
    }
}

pub struct GameEvent {
    pub game_id: String,
    pub user_id: UserId,
    pub bet: i64,
    pub payout: i64,
    pub win: bool,
}

impl GameEvent {
    pub fn new(
        id: impl Into<String>,
        user_id: UserId,
        bet: i64,
        payout: i64,
        win: bool,
    ) -> Self {
        Self { game_id: id.into(), user_id, bet, payout, win }
    }
}

pub struct ShopPurchaseEvent {
    pub user_id: UserId,
    pub item_id: String,
}

impl ShopPurchaseEvent {
    pub fn new(user_id: UserId, item_id: impl Into<String>) -> Self {
        Self { user_id, item_id: item_id.into() }
    }
}

pub struct SendEvent {
    pub amount: i64,
    pub sender: UserId,
}

impl SendEvent {
    #[must_use]
    pub const fn new(amount: i64, sender: UserId) -> Self {
        Self { amount, sender }
    }
}
