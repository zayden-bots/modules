use std::time::Duration;

pub const PIE_TTL_SECS: i64 = 60;
pub const PIE_GAP: Duration = Duration::from_secs(120);
pub const MAX_PIE_CHANNELS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieKind {
    Apple,
    Cherry,
    Golden,
}

impl PieKind {
    #[must_use]
    pub const fn code(self) -> char {
        match self {
            Self::Apple => 'a',
            Self::Cherry => 'c',
            Self::Golden => 'g',
        }
    }

    #[must_use]
    pub const fn from_code(c: char) -> Option<Self> {
        match c {
            'a' => Some(Self::Apple),
            'c' => Some(Self::Cherry),
            'g' => Some(Self::Golden),
            _ => None,
        }
    }

    #[must_use]
    pub const fn points(self) -> i32 {
        match self {
            Self::Apple => 1,
            Self::Cherry => 2,
            Self::Golden => 5,
        }
    }

    #[must_use]
    pub const fn emoji(self) -> &'static str {
        match self {
            Self::Apple => "🥧",
            Self::Cherry => "🍒",
            Self::Golden => "✨",
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Apple => "apple pie",
            Self::Cherry => "cherry pie",
            Self::Golden => "golden pie",
        }
    }

    #[must_use]
    pub const fn from_roll(roll: u8) -> Self {
        match roll {
            0..=69 => Self::Apple,
            70..=94 => Self::Cherry,
            95.. => Self::Golden,
        }
    }
}

#[must_use]
pub const fn should_spawn(rate: i16, roll: u8) -> bool {
    rate > 0 && (roll as i16) < rate
}

#[must_use]
pub const fn is_cold(spawned_unix: i64, now_unix: i64) -> bool {
    now_unix.saturating_sub(spawned_unix) > PIE_TTL_SECS
}
