use std::borrow::Cow;

use contracts::ContractError;
use jiff::Timestamp;
use zayden_core::FormatNum;
use zayden_core::error::{HandlerError, Respond};

use crate::ShopCurrency;

pub type Result<T> = std::result::Result<T, GamblingError>;

#[derive(Debug)]
pub enum GamblingError {
    Internal(String),

    InsufficientFunds {
        required: i64,
        currency: ShopCurrency,
    },
    MinimumBetAmount(i64),
    MaximumBetAmount(i64),
    MaximumSendAmount(i64),
    DailyClaimed(i64),
    OutOfStamina(Timestamp),
    GiftUsed(i64),
    SelfGift,
    SelfSend,
    NotInServer,
    /// A moderator took transfers away from one of the two.
    Restricted {
        yours: bool,
    },
    /// `at` is when the account becomes old enough, in Unix seconds.
    AccountTooNew {
        yours: bool,
        at: i64,
    },
    SendLimit {
        left: i64,
        resets: i64,
    },
    ReceiveLimit {
        left: i64,
        resets: i64,
    },
    NegativeAmount,
    ZeroAmount,
    InvalidPrediction,
    InvalidAmount,
    InsufficientCapacity(i64),
    TransactionConflict,
    ItemNotInInventory,
    InsufficientItemQuantity(i64),
    NotEnoughMiners {
        required: i64,
        current: i64,
    },
    OneAtATime,

    Serenity(serenity::Error),
    Sqlx(sqlx::Error),
}

impl GamblingError {
    pub fn internal(s: impl Into<String>) -> Self {
        Self::Internal(s.into())
    }
}

impl std::fmt::Display for GamblingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Internal(msg) => write!(f, "Internal error: {msg}"),
            Self::InsufficientFunds { required, currency } => write!(
                f,
                "You do not have enough to make this.\nYou need the following resource: {} {currency:?}",
                required.format()
            ),
            Self::MinimumBetAmount(min) => {
                write!(f, "The minimum bet for this game is `{}`!", min.format())
            },
            Self::MaximumBetAmount(max) => {
                write!(f, "The maximum bet you've unlocked is `{}`!", max.format())
            },
            Self::MaximumSendAmount(max) => {
                write!(f, "The maximum you can send is `{}`!", max.format())
            },
            Self::DailyClaimed(timestamp) => {
                write!(f, "You collected today, try again <t:{timestamp}:R>")
            },
            Self::OutOfStamina(timestamp) => {
                write!(f, "You're out of stamina! Try again <t:{timestamp}:R>")
            },
            Self::GiftUsed(timestamp) => write!(
                f,
                "You can only gift someone once a day, try again <t:{timestamp}:R>",
            ),
            Self::SelfGift => {
                write!(f, "You can't give yourself a gift... How selfish!")
            },
            Self::SelfSend => write!(f, "You cannot send funds to yourself"),
            Self::NotInServer => write!(f, "They aren't in this server."),
            Self::Restricted { yours: true } => write!(
                f,
                "A moderator has stopped you from moving coins to or from other members in this server."
            ),
            Self::Restricted { yours: false } => {
                write!(f, "They can't send or receive coins in this server.")
            },
            Self::AccountTooNew { yours: true, at } => write!(
                f,
                "Your account is too new to send coins. Try again <t:{at}:R>."
            ),
            Self::AccountTooNew { yours: false, at } => write!(
                f,
                "Their account is too new to receive coins. Try again <t:{at}:R>."
            ),
            Self::SendLimit { left, resets } => write!(
                f,
                "You can send `{}` more coins today. The limit resets <t:{resets}:R>.",
                left.format()
            ),
            Self::ReceiveLimit { left, resets } => write!(
                f,
                "They can receive `{}` more coins today. The limit resets <t:{resets}:R>.",
                left.format()
            ),
            Self::NegativeAmount => write!(f, "Amount cannot be negative"),
            Self::ZeroAmount => write!(f, "Amount cannot be 0"),
            Self::InvalidPrediction => write!(f, "Invalid prediction value."),
            Self::InvalidAmount => write!(f, "Invalid amount value."),
            Self::InsufficientCapacity(remaining) => write!(
                f,
                "You don't have enough capacity to buy that many.\nYou can buy `{remaining}` more before you are at capacity"
            ),
            Self::TransactionConflict => write!(
                f,
                "Your balance changed while that was being processed, so it was cancelled. Please try again."
            ),
            Self::ItemNotInInventory => {
                write!(f, "You don't have that item in your inventory.")
            },
            Self::InsufficientItemQuantity(quantity) => write!(
                f,
                "Cannot sell that many. You only have {} of this item.",
                quantity.format()
            ),
            Self::NotEnoughMiners { required, current } => write!(
                f,
                "You need at least `{}` miners before you can prestige.\nYou only have `{}`",
                required.format(),
                current.format()
            ),
            Self::OneAtATime => write!(
                f,
                "That item works for one game, so only one can be active at a time."
            ),

            Self::Serenity(e) => write!(f, "serenity: {e:?}"),
            Self::Sqlx(e) => write!(f, "sqlx: {e:?}"),
        }
    }
}

impl std::error::Error for GamblingError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Serenity(e) => Some(e),
            Self::Sqlx(e) => Some(e),
            Self::Internal(_)
            | Self::InsufficientFunds { .. }
            | Self::MinimumBetAmount(_)
            | Self::MaximumBetAmount(_)
            | Self::MaximumSendAmount(_)
            | Self::DailyClaimed(_)
            | Self::OutOfStamina(_)
            | Self::GiftUsed(_)
            | Self::SelfGift
            | Self::SelfSend
            | Self::NotInServer
            | Self::Restricted { .. }
            | Self::AccountTooNew { .. }
            | Self::SendLimit { .. }
            | Self::ReceiveLimit { .. }
            | Self::NegativeAmount
            | Self::ZeroAmount
            | Self::InvalidPrediction
            | Self::InvalidAmount
            | Self::InsufficientCapacity(_)
            | Self::TransactionConflict
            | Self::ItemNotInInventory
            | Self::InsufficientItemQuantity(_)
            | Self::NotEnoughMiners { .. }
            | Self::OneAtATime => None,
        }
    }
}

impl Respond for GamblingError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Serenity(_) | Self::Sqlx(_) | Self::Internal(_) => None,
            Self::InsufficientFunds { .. }
            | Self::MinimumBetAmount(_)
            | Self::MaximumBetAmount(_)
            | Self::MaximumSendAmount(_)
            | Self::DailyClaimed(_)
            | Self::OutOfStamina(_)
            | Self::GiftUsed(_)
            | Self::SelfGift
            | Self::SelfSend
            | Self::NotInServer
            | Self::Restricted { .. }
            | Self::AccountTooNew { .. }
            | Self::SendLimit { .. }
            | Self::ReceiveLimit { .. }
            | Self::NegativeAmount
            | Self::ZeroAmount
            | Self::InvalidPrediction
            | Self::InvalidAmount
            | Self::InsufficientCapacity(_)
            | Self::TransactionConflict
            | Self::ItemNotInInventory
            | Self::InsufficientItemQuantity(_)
            | Self::NotEnoughMiners { .. }
            | Self::OneAtATime => Some(Cow::Owned(self.to_string())),
        }
    }
}

impl From<serenity::Error> for GamblingError {
    fn from(value: serenity::Error) -> Self {
        Self::Serenity(value)
    }
}

impl From<sqlx::Error> for GamblingError {
    fn from(value: sqlx::Error) -> Self {
        Self::Sqlx(value)
    }
}

impl From<ContractError> for GamblingError {
    fn from(e: ContractError) -> Self {
        match e {
            ContractError::Db(e) => Self::Sqlx(e),
            e @ (ContractError::InvalidAmount(_)
            | ContractError::UnsupportedQuery(_)
            | ContractError::NoSwitches
            | ContractError::Other(_)) => Self::Internal(e.to_string()),
        }
    }
}

impl From<GamblingError> for ContractError {
    fn from(e: GamblingError) -> Self {
        if let GamblingError::Sqlx(e) = e {
            Self::Db(e)
        } else {
            Self::Other(Box::new(e))
        }
    }
}

impl From<HandlerError> for GamblingError {
    fn from(e: HandlerError) -> Self {
        match e {
            HandlerError::Discord(e) => Self::Serenity(e),
            HandlerError::Database(e) => Self::Sqlx(e),
            HandlerError::Module { source, .. } => {
                Self::Internal(source.to_string())
            },
        }
    }
}

impl From<GamblingError> for HandlerError {
    fn from(e: GamblingError) -> Self {
        match e {
            GamblingError::Sqlx(e) => Self::Database(e),
            GamblingError::Serenity(e) => Self::Discord(e),
            e @ (GamblingError::Internal(_)
            | GamblingError::InsufficientFunds { .. }
            | GamblingError::MinimumBetAmount(_)
            | GamblingError::MaximumBetAmount(_)
            | GamblingError::MaximumSendAmount(_)
            | GamblingError::DailyClaimed(_)
            | GamblingError::OutOfStamina(_)
            | GamblingError::GiftUsed(_)
            | GamblingError::SelfGift
            | GamblingError::SelfSend
            | GamblingError::NotInServer
            | GamblingError::Restricted { .. }
            | GamblingError::AccountTooNew { .. }
            | GamblingError::SendLimit { .. }
            | GamblingError::ReceiveLimit { .. }
            | GamblingError::NegativeAmount
            | GamblingError::ZeroAmount
            | GamblingError::InvalidPrediction
            | GamblingError::InvalidAmount
            | GamblingError::InsufficientCapacity(_)
            | GamblingError::TransactionConflict
            | GamblingError::ItemNotInInventory
            | GamblingError::InsufficientItemQuantity(_)
            | GamblingError::NotEnoughMiners { .. }
            | GamblingError::OneAtATime) => Self::from_respond(e),
        }
    }
}
