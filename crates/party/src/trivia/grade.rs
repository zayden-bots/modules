use std::collections::HashMap;
use std::time::Duration;

use moka::sync::Cache;

use super::{Answer, Question, QuestionKey, Response, Verdict};
use crate::prompt::Trivia;

#[must_use]
pub fn normalize(text: &str) -> String {
    let lowered: String = text
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let collapsed = lowered.split_whitespace().collect::<Vec<_>>().join(" ");
    for article in ["the ", "an ", "a "] {
        if let Some(rest) = collapsed.strip_prefix(article) {
            return rest.to_owned();
        }
    }
    collapsed
}

pub struct VerdictMemory {
    cache: Cache<(QuestionKey, String), bool>,
}

impl VerdictMemory {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: Cache::builder()
                .max_capacity(50_000)
                .time_to_idle(Duration::from_hours(24 * 30))
                .build(),
        }
    }

    #[must_use]
    pub fn get(&self, key: QuestionKey, normalized: &str) -> Option<bool> {
        self.cache.get(&(key, normalized.to_owned()))
    }

    pub fn remember(&self, key: QuestionKey, normalized: String, correct: bool) {
        self.cache.insert((key, normalized), correct);
    }
}

impl Default for VerdictMemory {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graded {
    pub decided: Vec<(i64, bool)>,
    pub pending: Vec<PendingGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingGroup {
    pub normalized: String,
    pub sample: String,
    pub users: Vec<i64>,
}

#[must_use]
pub fn auto_grade(
    question: &Question,
    key: QuestionKey,
    answers: &[Answer],
    memory: &VerdictMemory,
) -> Graded {
    let mut decided = Vec::new();
    let mut pending: Vec<PendingGroup> = Vec::new();
    let mut group_index: HashMap<String, usize> = HashMap::new();

    let accepted: Vec<String> = match &question.format {
        Trivia::Open { accepted } => accepted.iter().map(|a| normalize(a)).collect(),
        Trivia::Choice { .. } => Vec::new(),
    };

    for answer in answers.iter().filter(|a| a.verdict == Verdict::Pending) {
        match (&question.format, &answer.response) {
            (Trivia::Choice { answer: correct, .. }, Response::Choice(i)) => {
                decided.push((answer.user_id, i == correct));
            },
            (Trivia::Open { .. }, Response::Text(text)) => {
                let normalized = normalize(text);
                if accepted.contains(&normalized) {
                    decided.push((answer.user_id, true));
                } else if let Some(known) = memory.get(key, &normalized) {
                    decided.push((answer.user_id, known));
                } else if let Some(group) = group_index
                    .get(&normalized)
                    .and_then(|&index| pending.get_mut(index))
                {
                    group.users.push(answer.user_id);
                } else {
                    group_index.insert(normalized.clone(), pending.len());
                    pending.push(PendingGroup {
                        normalized,
                        sample: text.clone(),
                        users: vec![answer.user_id],
                    });
                }
            },
            _ => decided.push((answer.user_id, false)),
        }
    }

    Graded { decided, pending }
}
