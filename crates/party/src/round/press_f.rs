use std::collections::BTreeSet;

use crate::error::RoundError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PressF {
    pub thing: Option<String>,
    payers: BTreeSet<u64>,
}

impl PressF {
    #[must_use]
    pub const fn new(thing: Option<String>) -> Self {
        Self { thing, payers: BTreeSet::new() }
    }

    pub fn pay(&mut self, user: u64) -> Result<usize, RoundError> {
        if !self.payers.insert(user) {
            return Err(RoundError::AlreadyPaid);
        }
        Ok(self.payers.len())
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.payers.len()
    }
}
