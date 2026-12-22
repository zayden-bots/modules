use std::fmt;

use contracts::board::MAX_PAGE;
use contracts::{BoardDef, BoardPeriod, BoardQuery, Place};
use serenity::all::{GenericChannelId, GuildId};
use zayden_app::applications::Slot;
use zayden_core::paginate;

pub const PREFIX: &str = "lb:";

const MAX_KEY: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LbNav {
    Prev,
    Next,
    Me,
}

/// A `Place` without its guild, which always comes from the interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LbScope {
    Server,
    Channel(GenericChannelId),
    Global,
}

impl From<Place> for LbScope {
    fn from(place: Place) -> Self {
        match place {
            Place::Server(_) => Self::Server,
            Place::Channel { channel, .. } => Self::Channel(channel),
            Place::Global => Self::Global,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LbId<'a> {
    pub key: &'a str,
    pub scope: LbScope,
    pub period: BoardPeriod,
    /// The target page for `Prev` and `Next`, the current one for `Me`.
    pub page: u32,
    pub nav: LbNav,
}

impl<'a> LbId<'a> {
    #[must_use]
    pub fn parse(input: &'a str) -> Option<Self> {
        let parts: Vec<&str> = input.split(':').collect();
        let ["lb", "1", key, scope, period, page, nav] = *parts.as_slice() else {
            return None;
        };
        if !is_key(key) {
            return None;
        }
        Some(Self {
            key,
            scope: parse_scope(scope)?,
            period: match period {
                "a" => BoardPeriod::All,
                "w" => BoardPeriod::Week,
                "m" => BoardPeriod::Month,
                _ => return None,
            },
            page: paginate::parse_page(page, MAX_PAGE)?,
            nav: match nav {
                "p" => LbNav::Prev,
                "n" => LbNav::Next,
                "m" => LbNav::Me,
                _ => return None,
            },
        })
    }

    /// `None` when `board` no longer supports what the button asks for.
    #[must_use]
    pub fn query(
        &self,
        slot: Slot,
        guild: GuildId,
        board: &'static BoardDef,
    ) -> Option<BoardQuery> {
        let place = match self.scope {
            LbScope::Server => Place::Server(guild),
            LbScope::Channel(channel) => Place::Channel { guild, channel },
            LbScope::Global => Place::Global,
        };
        let supported = board.scopes.contains(&place.kind())
            && board.periods.contains(&self.period)
            && (self.nav != LbNav::Me || board.ranks_users);
        supported.then_some(BoardQuery {
            slot,
            board,
            place,
            period: self.period,
            start: None,
            page: self.page,
        })
    }
}

impl fmt::Display for LbId<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "lb:1:{}:", self.key)?;
        match self.scope {
            LbScope::Server => f.write_str("s")?,
            LbScope::Channel(channel) => write!(f, "c{:x}", channel.get())?,
            LbScope::Global => f.write_str("g")?,
        }
        let period = match self.period {
            BoardPeriod::All => "a",
            BoardPeriod::Week => "w",
            BoardPeriod::Month => "m",
        };
        let nav = match self.nav {
            LbNav::Prev => "p",
            LbNav::Next => "n",
            LbNav::Me => "m",
        };
        write!(f, ":{period}:{}:{nav}", self.page)
    }
}

fn is_key(s: &str) -> bool {
    (1..=MAX_KEY).contains(&s.len())
        && s.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_'))
}

fn parse_scope(s: &str) -> Option<LbScope> {
    match s {
        "s" => Some(LbScope::Server),
        "g" => Some(LbScope::Global),
        _ => parse_channel(s.strip_prefix('c')?).map(LbScope::Channel),
    }
}

fn parse_channel(hex: &str) -> Option<GenericChannelId> {
    if hex.starts_with('0')
        || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    // `GenericChannelId::new` panics on `u64::MAX`.
    u64::from_str_radix(hex, 16)
        .ok()
        .filter(|id| *id != u64::MAX)
        .map(GenericChannelId::new)
}
