mod config;
mod counting;

use std::time::Duration;

use serenity::all::{
    CreateCommand,
    GuildId,
    Permissions,
    ResolvedOption,
    ResolvedValue,
};
use zayden_core::{
    CommandMetadata,
    ComponentCtx,
    Cooldown,
    CooldownScope,
    InvocationCtx,
    SubCommandOptions,
    as_i64,
};

use crate::custom_id::CountingId;
use crate::error::{CountingError, Result};
use crate::state::CountingState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Counting,
    Config,
}

impl Command {
    pub(crate) const ALL: [Self; 2] = [Self::Counting, Self::Config];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Counting => "counting",
            Self::Config => "counting-config",
        }
    }

    pub(crate) fn definition(self) -> CreateCommand<'static> {
        match self {
            Self::Counting => counting::definition(),
            Self::Config => config::definition(),
        }
    }

    pub(crate) fn metadata(self) -> CommandMetadata {
        match self {
            Self::Counting => CommandMetadata {
                cooldown: Some(Cooldown::new(
                    Duration::from_secs(3),
                    CooldownScope::GuildUser,
                )),
                ..CommandMetadata::default()
            },
            Self::Config => CommandMetadata::default(),
        }
    }
}

pub(crate) async fn run_command(
    cmd: Command,
    state: &CountingState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    match cmd {
        Command::Counting => counting::run(cx).await,
        Command::Config => config::run(state, cx).await,
    }
}

pub(crate) async fn run_component(
    _state: &CountingState,
    cx: &ComponentCtx<'_>,
) -> Result<()> {
    let id: CountingId = cx.interaction.data.custom_id.parse()?;
    match id {
        CountingId::Leaderboard { board, period, channel_id, page, .. } => {
            counting::leaderboard_component(cx, board, period, channel_id, page)
                .await
        },
    }
}

fn subcommand<'a>(
    options: impl IntoIterator<Item = ResolvedOption<'a>>,
) -> Result<(&'a str, SubCommandOptions<'a>)> {
    options
        .into_iter()
        .find_map(|option| match option.value {
            ResolvedValue::SubCommand(sub) | ResolvedValue::SubCommandGroup(sub) => {
                Some((option.name, sub))
            },
            ResolvedValue::Autocomplete { .. }
            | ResolvedValue::Boolean(_)
            | ResolvedValue::Integer(_)
            | ResolvedValue::Number(_)
            | ResolvedValue::String(_)
            | ResolvedValue::Attachment(_)
            | ResolvedValue::Channel(_)
            | ResolvedValue::Role(_)
            | ResolvedValue::User(..)
            | ResolvedValue::Unresolved(_) => None,
        })
        .ok_or(CountingError::MissingOption("subcommand"))
}

fn guild_id(guild: Option<GuildId>) -> Result<i64> {
    guild.map(|guild| as_i64(guild.get())).ok_or(CountingError::GuildOnly)
}

#[must_use]
pub fn can_manage(permissions: Option<Permissions>) -> bool {
    permissions.is_some_and(|p| {
        p.intersects(Permissions::MANAGE_GUILD | Permissions::ADMINISTRATOR)
    })
}
