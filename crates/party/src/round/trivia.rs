use std::cmp::Reverse;
use std::collections::BTreeMap;

use jiff::Timestamp;

use crate::error::RoundError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub prompt_id: i64,
    pub body: String,
    pub choices: Vec<String>,
    pub answer: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reveal {
    pub answer: usize,
    pub correct: Vec<u64>,
    pub counts: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriviaSession {
    pub host: u64,
    pub deadline: Timestamp,
    question: Question,
    answers: BTreeMap<u64, usize>,
    closed: bool,
    round_no: u32,
    scores: BTreeMap<u64, u32>,
    last_reveal: Option<Reveal>,
}

impl TriviaSession {
    #[must_use]
    pub const fn new(host: u64, question: Question, deadline: Timestamp) -> Self {
        Self {
            host,
            deadline,
            question,
            answers: BTreeMap::new(),
            closed: false,
            round_no: 1,
            scores: BTreeMap::new(),
            last_reveal: None,
        }
    }

    #[must_use]
    pub const fn question(&self) -> &Question {
        &self.question
    }

    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    #[must_use]
    pub const fn last_reveal(&self) -> Option<&Reveal> {
        self.last_reveal.as_ref()
    }

    #[must_use]
    pub const fn round_no(&self) -> u32 {
        self.round_no
    }

    #[must_use]
    pub fn answered(&self) -> usize {
        self.answers.len()
    }

    pub fn answer(&mut self, user: u64, choice: usize) -> Result<(), RoundError> {
        if self.closed {
            return Err(RoundError::Ended);
        }
        if choice >= self.question.choices.len() {
            return Err(RoundError::InvalidChoice);
        }
        if self.answers.contains_key(&user) {
            return Err(RoundError::AlreadyAnswered);
        }
        self.answers.insert(user, choice);
        Ok(())
    }

    pub fn reveal(&mut self) -> Option<Reveal> {
        if self.closed {
            return None;
        }
        self.closed = true;

        let answer = self.question.answer;
        let mut counts = vec![0; self.question.choices.len()];
        let mut correct = Vec::new();
        for (&user, &choice) in &self.answers {
            if let Some(count) = counts.get_mut(choice) {
                *count += 1;
            }
            if choice == answer {
                correct.push(user);
            }
        }
        for &user in &correct {
            let score = self.scores.entry(user).or_insert(0);
            *score = score.saturating_add(1);
        }
        let reveal = Reveal { answer, correct, counts };
        self.last_reveal = Some(reveal.clone());
        Some(reveal)
    }

    pub fn next(
        &mut self,
        question: Question,
        deadline: Timestamp,
    ) -> Result<(), RoundError> {
        if !self.closed {
            return Err(RoundError::NotRevealed);
        }
        self.question = question;
        self.deadline = deadline;
        self.answers.clear();
        self.closed = false;
        self.last_reveal = None;
        self.round_no = self.round_no.saturating_add(1);
        Ok(())
    }

    #[must_use]
    pub fn scoreboard(&self) -> Vec<(u64, u32)> {
        let mut board: Vec<(u64, u32)> =
            self.scores.iter().map(|(&user, &score)| (user, score)).collect();
        board.sort_by_key(|&(user, score)| (Reverse(score), user));
        board
    }
}
