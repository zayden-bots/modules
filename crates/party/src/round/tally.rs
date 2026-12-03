use std::collections::BTreeMap;

use crate::error::RoundError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vote {
    Cast,
    Changed,
    Retracted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tally {
    options: usize,
    votes: BTreeMap<u64, usize>,
}

impl Tally {
    #[must_use]
    pub const fn new(options: usize) -> Self {
        Self { options, votes: BTreeMap::new() }
    }

    pub fn vote(&mut self, user: u64, option: usize) -> Result<Vote, RoundError> {
        if option >= self.options {
            return Err(RoundError::InvalidChoice);
        }
        match self.votes.get(&user) {
            Some(&current) if current == option => {
                self.votes.remove(&user);
                Ok(Vote::Retracted)
            },
            Some(_) => {
                self.votes.insert(user, option);
                Ok(Vote::Changed)
            },
            None => {
                self.votes.insert(user, option);
                Ok(Vote::Cast)
            },
        }
    }

    #[must_use]
    pub fn counts(&self) -> Vec<usize> {
        let mut counts = vec![0; self.options];
        for &option in self.votes.values() {
            if let Some(count) = counts.get_mut(option) {
                *count += 1;
            }
        }
        counts
    }

    #[must_use]
    pub fn voters(&self, option: usize) -> Vec<u64> {
        self.votes
            .iter()
            .filter(|&(_, &voted)| voted == option)
            .map(|(&user, _)| user)
            .collect()
    }

    #[must_use]
    pub fn total(&self) -> usize {
        self.votes.len()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TallyGame {
    Nhie,
    Wyr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TallyRound {
    pub game: TallyGame,
    pub prompt_id: i64,
    pub body: String,
    pub tally: Tally,
}
