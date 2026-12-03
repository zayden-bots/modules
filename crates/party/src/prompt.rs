use crate::error::{PartyError, Result};
use crate::kind::PromptKind;
use crate::rating::Rating;

const WYR_SEPARATOR: &str = " || ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trivia {
    pub choices: Vec<String>,
    pub answer: usize,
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
    let choices: Vec<String> =
        trivia.choices.iter().map(|choice| choice.trim().to_owned()).collect();
    let valid = (2..=4).contains(&choices.len())
        && choices.iter().all(|choice| (1..=100).contains(&choice.chars().count()))
        && trivia.answer < choices.len();
    if !valid {
        return Err(PartyError::InvalidTrivia);
    }

    Ok(Trivia { choices, answer: trivia.answer })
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

pub(crate) fn trivia_columns(
    trivia: Option<&Trivia>,
) -> Result<(Option<&[String]>, Option<i16>)> {
    let Some(trivia) = trivia else {
        return Ok((None, None));
    };
    let answer =
        i16::try_from(trivia.answer).ok().ok_or(PartyError::InvalidTrivia)?;
    Ok((Some(trivia.choices.as_slice()), Some(answer)))
}

pub(crate) fn from_row(
    id: i64,
    kind: &str,
    rating: &str,
    body: String,
    choices: Option<Vec<String>>,
    answer: Option<i16>,
) -> Result<Prompt> {
    let trivia = match (choices, answer) {
        (Some(choices), Some(answer)) => {
            let answer = usize::try_from(answer)
                .ok()
                .filter(|answer| *answer < choices.len())
                .ok_or(PartyError::InvalidTrivia)?;
            Some(Trivia { choices, answer })
        },
        (None, None) => None,
        (Some(_), None) | (None, Some(_)) => return Err(PartyError::InvalidTrivia),
    };

    Ok(Prompt { id, kind: kind.parse()?, rating: rating.parse()?, body, trivia })
}
