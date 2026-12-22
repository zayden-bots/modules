use std::borrow::Cow;

use zayden_core::error::{HandlerError, Respond};

use crate::lines::{MAX_HOURS, MAX_LINE_CHARS, MAX_TIMES};

pub type Result<T, E = PunishmentError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum PunishmentError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Discord(#[from] serenity::Error),
    #[error(transparent)]
    Handler(#[from] HandlerError),
    #[error("This command only works in a server.")]
    GuildOnly,
    #[error("unknown subcommand {0}")]
    UnknownSubcommand(String),
    #[error(
        "Punishments aren't set up here. An admin can pick a channel and a role with `/admin punish`."
    )]
    NotSetUp,
    #[error("You don't have the role for that.")]
    NotAllowed,
    #[error("Bots don't write lines. Pick a person.")]
    TargetIsBot,
    #[error("They aren't in this server.")]
    TargetNotHere,
    #[error("They already have a punishment to finish.")]
    AlreadyActive,
    #[error("There's nothing to finish there.")]
    NothingActive,
    #[error("Only whoever set it, or someone with Manage Server, can cancel it.")]
    NotIssuer,
    #[error("The line needs some words in it.")]
    EmptyLine,
    #[error("Keep the line to {} characters.", MAX_LINE_CHARS)]
    LineTooLong,
    #[error("The line can't hold mentions or links.")]
    LineHasMention,
    #[error("It has to be between 1 and {} times.", MAX_TIMES)]
    BadTimes,
    #[error("The deadline has to be between 1 and {} hours.", MAX_HOURS)]
    BadDeadline,
    #[error(
        "I couldn't open a private thread in <#{0}>. Run `/admin punish` to see which permissions I'm missing there."
    )]
    ThreadFailed(u64),
    #[error("I couldn't add them to the thread. Check that they can see <#{0}>.")]
    MemberNotAdded(u64),
}

impl Respond for PunishmentError {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Database(_) | Self::Discord(_) | Self::UnknownSubcommand(_) => {
                None
            },
            Self::Handler(error) => error.user_message().map(Cow::Borrowed),
            Self::GuildOnly
            | Self::NotSetUp
            | Self::NotAllowed
            | Self::TargetIsBot
            | Self::TargetNotHere
            | Self::AlreadyActive
            | Self::NothingActive
            | Self::NotIssuer
            | Self::EmptyLine
            | Self::LineTooLong
            | Self::LineHasMention
            | Self::BadTimes
            | Self::BadDeadline
            | Self::ThreadFailed(_)
            | Self::MemberNotAdded(_) => Some(Cow::Owned(self.to_string())),
        }
    }
}

impl From<PunishmentError> for HandlerError {
    fn from(error: PunishmentError) -> Self {
        Self::from_respond(error)
    }
}
