mod config;
mod hangman;
mod scramble;

use std::time::Duration;

use contracts::umbrella::{ADMIN, PLAY};
use contracts::{ActivityCx, activity};
use jiff::Timestamp;
use serenity::all::{
    Colour,
    CreateCommandOption,
    CreateEmbed,
    GuildId,
    Permissions,
};
use zayden_core::{
    CommandMetadata,
    ComponentCtx,
    Cooldown,
    CooldownScope,
    InvocationCtx,
    Umbrella,
    as_i64,
    update,
};

use crate::activity::game_won;
use crate::custom_id::ArcadeId;
use crate::error::{ArcadeError, Result};
use crate::game::Game;
use crate::state::ArcadeState;
use crate::{pie, scores, tasks};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Hangman,
    Scramble,
    Config,
}

impl Command {
    pub(crate) const ALL: [Self; 3] = [Self::Hangman, Self::Scramble, Self::Config];

    pub(crate) const fn umbrella(self) -> &'static Umbrella {
        match self {
            Self::Hangman | Self::Scramble => &PLAY,
            Self::Config => &ADMIN,
        }
    }

    pub(crate) const fn group(self) -> Option<&'static str> {
        match self {
            Self::Hangman | Self::Scramble => Some("arcade"),
            Self::Config => None,
        }
    }

    pub(crate) fn definition(self) -> CreateCommandOption<'static> {
        match self {
            Self::Hangman => hangman::definition(),
            Self::Scramble => scramble::definition(),
            Self::Config => config::definition(),
        }
    }

    pub(crate) fn metadata(self) -> CommandMetadata {
        match self {
            Self::Hangman => CommandMetadata {
                cooldown: Some(Cooldown::new(
                    Duration::from_secs(5),
                    CooldownScope::GuildUser,
                )),
                ..CommandMetadata::default()
            },
            Self::Scramble => CommandMetadata {
                cooldown: Some(Cooldown::new(
                    Duration::from_secs(10),
                    CooldownScope::Channel,
                )),
                ..CommandMetadata::default()
            },
            Self::Config => CommandMetadata {
                required_perms: Permissions::MANAGE_GUILD,
                ..CommandMetadata::default()
            },
        }
    }
}

pub(crate) async fn run_command(
    cmd: Command,
    state: &ArcadeState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    match cmd {
        Command::Hangman => hangman::run(cx).await,
        Command::Scramble => scramble::run(state, cx).await,
        Command::Config => config::run(state, cx).await,
    }
}

pub(crate) async fn run_component(
    state: &ArcadeState,
    cx: &ComponentCtx<'_>,
) -> Result<()> {
    let id: ArcadeId = cx.interaction.data.custom_id.parse()?;
    match id {
        ArcadeId::Pie { kind, spawned } => catch_pie(state, cx, kind, spawned).await,
        ArcadeId::Hangman { game, action } => {
            hangman::component(state, cx, game, action).await
        },
    }
}

pub(crate) fn cold_embed() -> CreateEmbed<'static> {
    CreateEmbed::new().title("🥧 This pie went cold.")
}

async fn catch_pie(
    state: &ArcadeState,
    cx: &ComponentCtx<'_>,
    kind: pie::PieKind,
    spawned: i64,
) -> Result<()> {
    let http = &cx.ctx.http;
    if pie::is_cold(spawned, Timestamp::now().as_second()) {
        return update(http, cx.interaction, cold_embed(), Vec::new()).await;
    }
    let message_id = cx.interaction.message.id.get();
    if !state.pie_claims.claim(message_id) {
        return Err(ArcadeError::PieTaken);
    }

    let user = cx.interaction.user().id;
    let embed = CreateEmbed::new()
        .title(format!("{} Pie caught!", kind.emoji()))
        .description(format!(
            "<@{user}> caught the {}! (+{})",
            kind.name(),
            kind.points()
        ))
        .colour(Colour::GOLD);
    update::<ArcadeError>(http, cx.interaction, embed, Vec::new()).await?;

    let guild = cx.interaction.guild_id.ok_or(ArcadeError::GuildOnly)?;
    scores::award(
        &cx.app.db,
        &cx.caps,
        cx.me.slot,
        as_i64(guild.get()),
        as_i64(user.get()),
        Game::Pie,
        kind.points(),
    )
    .await?;
    if let Err(error) = tasks::cancel(
        &cx.app.db,
        cx.me.application_i64(),
        &tasks::pie_key(message_id),
    )
    .await
    {
        tracing::warn!(?error, "arcade pie expire cancel failed");
    }
    let won =
        game_won(guild, cx.me.slot, user, cx.interaction.channel_id, message_id);
    activity::emit(&ActivityCx { http, app: &cx.app, caps: &cx.caps }, &[won]).await;
    Ok(())
}

fn guild_id(guild: Option<GuildId>) -> Result<i64> {
    guild.map(|guild| as_i64(guild.get())).ok_or(ArcadeError::GuildOnly)
}
