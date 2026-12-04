mod animal;
mod chess;
mod config;
mod freegames;

use std::time::Duration;

use serenity::all::{CreateCommand, GuildId, Permissions};
use zayden_core::{
    CommandMetadata,
    ComponentCtx,
    Cooldown,
    CooldownScope,
    InvocationCtx,
    as_i64,
};

use crate::custom_id;
use crate::error::{DiscoverError, Result};
use crate::state::DiscoverState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Chess,
    Animal,
    FreeGames,
    Config,
}

impl Command {
    pub(crate) const ALL: [Self; 4] =
        [Self::Chess, Self::Animal, Self::FreeGames, Self::Config];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Chess => "chess",
            Self::Animal => "animal",
            Self::FreeGames => "freegames",
            Self::Config => "discover-config",
        }
    }

    pub(crate) fn definition(self) -> CreateCommand<'static> {
        match self {
            Self::Chess => chess::definition(),
            Self::Animal => animal::definition(),
            Self::FreeGames => freegames::definition(),
            Self::Config => config::definition(),
        }
    }

    pub(crate) fn metadata(self) -> CommandMetadata {
        match self {
            Self::Chess | Self::FreeGames => CommandMetadata {
                cooldown: Some(Cooldown::new(
                    Duration::from_secs(10),
                    CooldownScope::User,
                )),
                ..CommandMetadata::default()
            },
            Self::Animal => CommandMetadata {
                cooldown: Some(Cooldown::new(
                    Duration::from_secs(3),
                    CooldownScope::User,
                )),
                ..CommandMetadata::default()
            },
            Self::Config => CommandMetadata::default(),
        }
    }
}

pub(crate) async fn run_command(
    cmd: Command,
    state: &DiscoverState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    match cmd {
        Command::Chess => chess::run(state, cx).await,
        Command::Animal => animal::run(cx).await,
        Command::FreeGames => freegames::run(state, cx).await,
        Command::Config => config::run(cx).await,
    }
}

pub(crate) async fn run_component(
    state: &DiscoverState,
    cx: &ComponentCtx<'_>,
) -> Result<()> {
    let custom_id = &cx.interaction.data.custom_id;
    let id = custom_id::parse_solution(custom_id)
        .ok_or_else(|| DiscoverError::InvalidCustomId(custom_id.to_string()))?;
    chess::show_solution(state, cx, id).await
}

fn guild_id(guild: Option<GuildId>) -> Result<i64> {
    guild.map(|guild| as_i64(guild.get())).ok_or(DiscoverError::GuildOnly)
}

#[must_use]
pub fn can_manage(permissions: Option<Permissions>) -> bool {
    permissions.is_some_and(|p| {
        p.intersects(Permissions::MANAGE_GUILD | Permissions::ADMINISTRATOR)
    })
}
