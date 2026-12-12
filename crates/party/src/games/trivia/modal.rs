use serenity::all::{
    CreateInputText,
    CreateLabel,
    CreateModal,
    CreateModalComponent,
    InputTextStyle,
};

use crate::custom_id::PartyId;

pub(crate) fn answer_modal(round: i64) -> CreateModal<'static> {
    CreateModal::new(PartyId::TriviaAnswerModal { round }.to_string(), "Your answer")
        .components(vec![CreateModalComponent::Label(CreateLabel::input_text(
            "Your answer",
            CreateInputText::new(InputTextStyle::Short, "answer")
                .max_length(100)
                .required(true),
        ))])
}

pub(crate) fn question_modal(
    custom_id: String,
    title: &'static str,
    question: Option<String>,
) -> CreateModal<'static> {
    let mut question_input =
        CreateInputText::new(InputTextStyle::Paragraph, "question")
            .max_length(500)
            .required(true);
    if let Some(question) = question {
        question_input = question_input.value(question);
    }
    CreateModal::new(custom_id, title).components(vec![
        CreateModalComponent::Label(CreateLabel::input_text(
            "Question",
            question_input,
        )),
        CreateModalComponent::Label(CreateLabel::input_text(
            "Correct answer",
            CreateInputText::new(InputTextStyle::Short, "answer")
                .max_length(100)
                .required(true),
        )),
        CreateModalComponent::Label(CreateLabel::input_text(
            "Wrong choices (one per line, max 3)",
            CreateInputText::new(InputTextStyle::Paragraph, "wrong")
                .placeholder("Leave empty for an open-ended question")
                .required(false),
        )),
        CreateModalComponent::Label(CreateLabel::input_text(
            "Also accept (open-ended only)",
            CreateInputText::new(InputTextStyle::Paragraph, "accept")
                .placeholder("One alternative answer per line")
                .required(false),
        )),
    ])
}
