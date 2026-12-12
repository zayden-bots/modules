use crate::error::{PartyError, Result};
use crate::kind::PromptKind;
use crate::rating::Rating;

const WYR_SEPARATOR: &str = " || ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trivia {
    Choice { choices: Vec<String>, answer: usize },
    Open { accepted: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub id: i64,
    pub kind: PromptKind,
    pub rating: Rating,
    pub body: String,
    pub trivia: Option<Trivia>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPrompt {
    pub body: String,
    pub trivia: Option<Trivia>,
}

impl NewPrompt {
    /// Trims `body` and each choice.
    pub fn validated(self, kind: PromptKind) -> Result<Self> {
        let body = self.body.trim().to_owned();
        if body.is_empty() || body.chars().count() > 500 {
            return Err(PartyError::InvalidBody);
        }
        if kind == PromptKind::Wyr && wyr_options(&body).is_none() {
            return Err(PartyError::InvalidBody);
        }

        let trivia = if kind == PromptKind::Trivia {
            let trivia = self.trivia.ok_or(PartyError::InvalidTrivia)?;
            Some(validated_trivia(&trivia)?)
        } else if self.trivia.is_some() {
            return Err(PartyError::UnexpectedTrivia);
        } else {
            None
        };

        Ok(Self { body, trivia })
    }
}

fn validated_trivia(trivia: &Trivia) -> Result<Trivia> {
    match trivia {
        Trivia::Choice { choices, answer } => {
            let choices: Vec<String> =
                choices.iter().map(|choice| choice.trim().to_owned()).collect();
            let valid = (2..=4).contains(&choices.len())
                && choices
                    .iter()
                    .all(|choice| (1..=100).contains(&choice.chars().count()))
                && *answer < choices.len();
            if !valid {
                return Err(PartyError::InvalidTrivia);
            }

            Ok(Trivia::Choice { choices, answer: *answer })
        },
        Trivia::Open { accepted } => {
            let accepted: Vec<String> = accepted
                .iter()
                .map(|entry| entry.trim().to_owned())
                .filter(|entry| !entry.is_empty())
                .collect();
            let valid = (1..=10).contains(&accepted.len())
                && accepted
                    .iter()
                    .all(|entry| (1..=100).contains(&entry.chars().count()));
            if !valid {
                return Err(PartyError::InvalidTrivia);
            }

            Ok(Trivia::Open { accepted })
        },
    }
}

#[must_use]
pub fn wyr_options(body: &str) -> Option<(&str, &str)> {
    let (left, right) = body.split_once(WYR_SEPARATOR)?;
    if right.contains(WYR_SEPARATOR) {
        return None;
    }

    let (left, right) = (left.trim(), right.trim());
    if left.is_empty() || right.is_empty() {
        return None;
    }
    Some((left, right))
}

pub(crate) struct TriviaColumns<'a> {
    pub choices: Option<&'a [String]>,
    pub answer: Option<i16>,
    pub accepted: Option<&'a [String]>,
}

pub(crate) fn trivia_columns(trivia: Option<&Trivia>) -> Result<TriviaColumns<'_>> {
    match trivia {
        None => Ok(TriviaColumns { choices: None, answer: None, accepted: None }),
        Some(Trivia::Choice { choices, answer }) => {
            let answer =
                i16::try_from(*answer).ok().ok_or(PartyError::InvalidTrivia)?;
            Ok(TriviaColumns {
                choices: Some(choices.as_slice()),
                answer: Some(answer),
                accepted: None,
            })
        },
        Some(Trivia::Open { accepted }) => Ok(TriviaColumns {
            choices: None,
            answer: None,
            accepted: Some(accepted.as_slice()),
        }),
    }
}

pub(crate) fn trivia_from_columns(
    choices: Option<Vec<String>>,
    answer: Option<i16>,
    accepted: Option<Vec<String>>,
) -> Result<Option<Trivia>> {
    match (choices, answer, accepted) {
        (Some(choices), Some(answer), None) => {
            let answer = usize::try_from(answer)
                .ok()
                .filter(|answer| *answer < choices.len())
                .ok_or(PartyError::InvalidTrivia)?;
            Ok(Some(Trivia::Choice { choices, answer }))
        },
        (None, None, Some(accepted)) => Ok(Some(Trivia::Open { accepted })),
        (None, None, None) => Ok(None),
        _ => Err(PartyError::InvalidTrivia),
    }
}

pub(crate) fn from_row(
    id: i64,
    kind: &str,
    rating: &str,
    body: String,
    choices: Option<Vec<String>>,
    answer: Option<i16>,
    accepted: Option<Vec<String>>,
) -> Result<Prompt> {
    let trivia = trivia_from_columns(choices, answer, accepted)?;
    Ok(Prompt { id, kind: kind.parse()?, rating: rating.parse()?, body, trivia })
}
