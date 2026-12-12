use crate::error::{PartyError, Result};
use crate::kind::PromptKind;
use crate::prompt::{NewPrompt, Trivia};

pub struct QuestionFields {
    pub question: String,
    pub answer: String,
    pub wrong: String,
    pub accept: String,
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn parse_custom(question: &str, answer: Option<&str>) -> Result<NewPrompt> {
    if let Some(answer) = answer.filter(|answer| !answer.trim().is_empty()) {
        let fields = QuestionFields {
            question: question.to_owned(),
            answer: answer.to_owned(),
            wrong: String::new(),
            accept: String::new(),
        };
        return parse_question(fields, 0);
    }

    let body = question.trim();
    if body.is_empty() || body.chars().count() > 500 {
        return Err(PartyError::InvalidQuestion);
    }
    Ok(NewPrompt {
        body: body.to_owned(),
        trivia: Some(Trivia::Open { accepted: Vec::new() }),
    })
}

pub fn parse_question(
    fields: QuestionFields,
    insert_at: usize,
) -> Result<NewPrompt> {
    let mut wrong = lines(&fields.wrong);
    let accept = lines(&fields.accept);
    let answer = fields.answer.trim().to_owned();

    let trivia = if wrong.is_empty() {
        Trivia::Open { accepted: std::iter::once(answer).chain(accept).collect() }
    } else if accept.is_empty() {
        if wrong.len() > 3 {
            return Err(PartyError::InvalidQuestion);
        }
        let index = insert_at % (wrong.len() + 1);
        wrong.insert(index, answer);
        Trivia::Choice { choices: wrong, answer: index }
    } else {
        return Err(PartyError::OpenWithChoices);
    };

    NewPrompt { body: fields.question, trivia: Some(trivia) }
        .validated(PromptKind::Trivia)
        .map_err(|error| {
            if matches!(error, PartyError::InvalidTrivia | PartyError::InvalidBody) {
                PartyError::InvalidQuestion
            } else {
                error
            }
        })
}
