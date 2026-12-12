use party::trivia::question::{QuestionFields, parse_custom, parse_question};
use party::{PartyError, Trivia};

fn fields(wrong: &str, accept: &str) -> QuestionFields {
    QuestionFields {
        question: " Capital of France? ".to_owned(),
        answer: " Paris ".to_owned(),
        wrong: wrong.to_owned(),
        accept: accept.to_owned(),
    }
}

#[test]
fn multiple_choice_inserts_answer_at_position() {
    let new = parse_question(fields("Rome\n\n Berlin \nMadrid", ""), 1).unwrap();
    assert_eq!(new.body, "Capital of France?");
    assert_eq!(
        new.trivia,
        Some(Trivia::Choice {
            choices: vec![
                "Rome".into(),
                "Paris".into(),
                "Berlin".into(),
                "Madrid".into()
            ],
            answer: 1,
        })
    );

    let new = parse_question(fields("Rome\nBerlin", ""), 7).unwrap();
    assert_eq!(
        new.trivia,
        Some(Trivia::Choice {
            choices: vec!["Rome".into(), "Paris".into(), "Berlin".into()],
            answer: 1,
        })
    );
}

#[test]
fn open_question_collects_alternatives() {
    let new =
        parse_question(fields("", "paris, france\n\n City of Light "), 0).unwrap();
    assert_eq!(
        new.trivia,
        Some(Trivia::Open {
            accepted: vec![
                "Paris".into(),
                "paris, france".into(),
                "City of Light".into()
            ],
        })
    );
}

#[test]
fn choices_and_alternatives_conflict() {
    let result = parse_question(fields("Rome", "Parisian"), 0);
    assert!(matches!(result, Err(PartyError::OpenWithChoices)));
}

#[test]
fn too_many_wrong_choices_rejected() {
    let result = parse_question(fields("a\nb\nc\nd", ""), 0);
    assert!(matches!(result, Err(PartyError::InvalidQuestion)));
}

#[test]
fn empty_answer_is_an_invalid_question() {
    let mut empty = fields("", "");
    empty.answer = "  ".to_owned();
    let result = parse_question(empty, 0);
    assert!(matches!(result, Err(PartyError::InvalidQuestion)));
}

#[test]
fn custom_without_answer_is_open_with_no_accepted_answers() {
    for answer in [None, Some("  ")] {
        let new = parse_custom(" Best city? ", answer).unwrap();
        assert_eq!(new.body, "Best city?");
        assert_eq!(new.trivia, Some(Trivia::Open { accepted: Vec::new() }));
    }
    assert!(matches!(parse_custom("  ", None), Err(PartyError::InvalidQuestion)));
}

#[test]
fn custom_with_answer_is_open() {
    let new = parse_custom("Capital of France?", Some(" Paris ")).unwrap();
    assert_eq!(new.trivia, Some(Trivia::Open { accepted: vec!["Paris".into()] }));
}
