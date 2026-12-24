use std::collections::BTreeMap;

use crate::error::RoundError;

pub const MAX_PLAYERS: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Joining,
    Voting,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    pub id: u64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MostLikely {
    pub prompt_id: i64,
    pub body: String,
    pub host: u64,
    pub deadline: jiff::Timestamp,
    phase: Phase,
    players: Vec<Player>,
    votes: BTreeMap<u64, u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    pub player: Player,
    pub votes: usize,
}

impl MostLikely {
    #[must_use]
    pub fn new(
        prompt_id: i64,
        body: String,
        host: Player,
        deadline: jiff::Timestamp,
    ) -> Self {
        Self {
            prompt_id,
            body,
            host: host.id,
            deadline,
            phase: Phase::Joining,
            players: vec![host],
            votes: BTreeMap::new(),
        }
    }

    #[must_use]
    pub const fn phase(&self) -> Phase {
        self.phase
    }

    #[must_use]
    pub fn players(&self) -> &[Player] {
        &self.players
    }

    #[must_use]
    pub fn votes_cast(&self) -> usize {
        self.votes.len()
    }

    fn is_player(&self, id: u64) -> bool {
        self.players.iter().any(|p| p.id == id)
    }

    const fn require_joining(&self) -> Result<(), RoundError> {
        match self.phase {
            Phase::Joining => Ok(()),
            Phase::Voting => Err(RoundError::NotJoining),
            Phase::Closed => Err(RoundError::Ended),
        }
    }

    pub fn join(&mut self, player: Player) -> Result<(), RoundError> {
        self.require_joining()?;
        if self.is_player(player.id) {
            return Err(RoundError::AlreadyJoined);
        }
        if self.players.len() >= MAX_PLAYERS {
            return Err(RoundError::Full);
        }
        self.players.push(player);
        Ok(())
    }

    /// Adds players until the round is full, skipping whoever is already in.
    pub fn seat(&mut self, players: impl IntoIterator<Item = Player>) {
        for player in players {
            if self.join(player) == Err(RoundError::Full) {
                break;
            }
        }
    }

    pub fn start(&mut self, user: u64) -> Result<(), RoundError> {
        self.require_joining()?;
        if user != self.host {
            return Err(RoundError::NotHost);
        }
        self.begin_voting()
    }

    pub fn force_start(&mut self) -> Result<(), RoundError> {
        self.require_joining()?;
        self.begin_voting()
    }

    const fn begin_voting(&mut self) -> Result<(), RoundError> {
        if self.players.len() < 2 {
            return Err(RoundError::NotEnoughPlayers);
        }
        self.phase = Phase::Voting;
        Ok(())
    }

    pub fn vote(&mut self, voter: u64, target: u64) -> Result<(), RoundError> {
        match self.phase {
            Phase::Closed => return Err(RoundError::Ended),
            Phase::Joining => return Err(RoundError::NotVoting),
            Phase::Voting => {},
        }
        if !self.is_player(voter) {
            return Err(RoundError::NotAPlayer);
        }
        if !self.is_player(target) {
            return Err(RoundError::InvalidTarget);
        }
        self.votes.insert(voter, target);
        Ok(())
    }

    #[must_use]
    pub fn all_voted(&self) -> bool {
        self.phase == Phase::Voting && self.votes.len() == self.players.len()
    }

    pub fn close(&mut self) -> Vec<Standing> {
        self.phase = Phase::Closed;
        let mut standings: Vec<Standing> = self
            .players
            .iter()
            .map(|player| Standing {
                player: player.clone(),
                votes: self.votes.values().filter(|&&t| t == player.id).count(),
            })
            .collect();
        standings.sort_by_key(|s| std::cmp::Reverse(s.votes));
        standings
    }
}
