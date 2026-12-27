use serenity::all::{
    ButtonStyle,
    CreateAllowedMentions,
    CreateButton,
    CreateComponent,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
};
use tracing::error;
use zayden_core::{HandlerError, button, button_row};

use crate::fields::Kind;
use crate::ids;

pub(crate) struct Reply {
    pub(crate) content: String,
    pub(crate) buttons: Vec<CreateButton<'static>>,
}

impl Reply {
    pub(crate) fn new(content: impl Into<String>) -> Self {
        Self { content: content.into(), buttons: Vec::new() }
    }

    pub(crate) fn button(mut self, button: CreateButton<'static>) -> Self {
        self.buttons.push(button);
        self
    }

    fn message(self) -> CreateInteractionResponseMessage<'static> {
        CreateInteractionResponseMessage::new()
            .content(self.content)
            .components(rows(self.buttons))
            .allowed_mentions(CreateAllowedMentions::new())
    }

    pub(crate) fn private(self) -> CreateInteractionResponse<'static> {
        CreateInteractionResponse::Message(self.message().ephemeral(true))
    }

    pub(crate) fn update(self) -> CreateInteractionResponse<'static> {
        CreateInteractionResponse::UpdateMessage(self.message())
    }
}

pub(crate) fn settled_text(result: Result<String, HandlerError>) -> String {
    result.unwrap_or_else(|error| {
        error.user_message().map_or_else(
            || {
                error!(?error, "marketplace request failed");
                "Something went wrong. Try again in a moment.".to_owned()
            },
            ToOwned::to_owned,
        )
    })
}

pub(crate) fn rows(
    buttons: Vec<CreateButton<'static>>,
) -> Vec<CreateComponent<'static>> {
    if buttons.is_empty() { Vec::new() } else { vec![button_row(buttons)] }
}

pub(crate) fn fix_button(kind: Kind, label: &'static str) -> CreateButton<'static> {
    let id = format!("{}{}", ids::NEW, kind.as_str());
    button(id, label, ButtonStyle::Primary)
}

pub(crate) fn media_button(
    kind: Kind,
    label: &'static str,
) -> CreateButton<'static> {
    let id = format!("{}{}", ids::MEDIA, kind.as_str());
    button(id, label, ButtonStyle::Primary)
}
