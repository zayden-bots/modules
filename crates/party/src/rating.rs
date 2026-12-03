use std::fmt;
use std::str::FromStr;

use crate::error::PartyError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rating {
    Teen,
    Adult,
}

impl Rating {
    pub const ALL: [Self; 2] = [Self::Teen, Self::Adult];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Teen => "teen",
            Self::Adult => "adult",
        }
    }
}

impl FromStr for Rating {
    type Err = PartyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|rating| rating.as_str() == s).ok_or_else(|| {
            PartyError::UnknownValue { field: "rating", value: s.to_owned() }
        })
    }
}

impl fmt::Display for Rating {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
