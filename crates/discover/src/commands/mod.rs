mod animal;
mod chess;
pub(crate) mod config;
mod freegames;
mod solve;

use std::time::Duration;

use serenity::all::{CreateCommand, GuildId};
use zayden_core::{
    CommandMetadata,
    ComponentCtx,
    Cooldown,
    CooldownScope,
    InvocationCtx,
    ModalCtx,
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
}

impl Command {
    pub(crate) const ALL: [Self; 3] = [Self::Chess, Self::Animal, Self::FreeGames];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Chess => "chess",
            Self::Animal => "animal",
            Self::FreeGames => "freegames",
        }
    }

    pub(crate) fn definition(self) -> CreateCommand<'static> {
        match self {
            Self::Chess => chess::definition(),
            Self::Animal => animal::definition(),
            Self::FreeGames => freegames::definition(),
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
    }
}

pub(crate) async fn run_component(
    state: &DiscoverState,
    cx: &ComponentCtx<'_>,
) -> Result<()> {
    let custom_id = &cx.interaction.data.custom_id;
    if let Some(id) = custom_id::parse_solve(custom_id) {
        return solve::open(state, cx, id).await;
    }
    let id = custom_id::parse_solution(custom_id)
        .ok_or_else(|| DiscoverError::InvalidCustomId(custom_id.to_string()))?;
    chess::show_solution(state, cx, id).await
}

pub(crate) async fn run_modal(
    state: &DiscoverState,
    cx: &ModalCtx<'_>,
) -> Result<()> {
    let custom_id = &cx.interaction.data.custom_id;
    let id = custom_id::parse_solve(custom_id)
        .ok_or_else(|| DiscoverError::InvalidCustomId(custom_id.to_string()))?;
    solve::submit(state, cx, id).await
}

fn guild_id(guild: Option<GuildId>) -> Result<i64> {
    guild.map(|guild| as_i64(guild.get())).ok_or(DiscoverError::GuildOnly)
}
