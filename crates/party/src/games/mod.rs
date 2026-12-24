mod emote;
pub(crate) mod most_likely;
mod nhie;
mod oracle;
mod press_f;
mod qotd;
mod ship;
mod spin;
mod tod;
mod toys;
pub(crate) mod trivia;
mod wyr;

use contracts::umbrella::{ADMIN, FUN, PLAY};
pub(crate) use emote::{REPORT_GIF, report_command, report_definition};
use serenity::all::{
    CommandOptionType,
    CreateCommandOption,
    CreateComponent,
    CreateEmbed,
    EditInteractionResponse,
    EditMessage,
    GenericChannelId,
    GuildId,
    Message,
    MessageId,
    Permissions,
};
use serenity::http::Http;
use zayden_core::{
    AutocompleteCtx,
    CommandMetadata,
    ComponentCtx,
    Cooldown,
    CooldownScope,
    InvocationCtx,
    ModalCtx,
    Umbrella,
    as_i64,
    edit_if_present,
    reply,
};

use crate::action::EMOTE_COOLDOWN;
use crate::custom_id::PartyId;
use crate::error::{PartyError, Result};
use crate::rating::Rating;
use crate::state::PartyState;
use crate::tasks::RoundMessage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fragment {
    Tod,
    Nhie,
    Wyr,
    MostLikely,
    Trivia,
    EightBall,
    Rate,
    Choose,
    Reverse,
    Joke,
    Bored,
    Fortune,
    Ship,
    Spin,
    Emote,
    PressF,
    TriviaConfig,
    Qotd,
}

impl Fragment {
    pub(crate) const ALL: [Self; 18] = [
        Self::Tod,
        Self::Nhie,
        Self::Wyr,
        Self::MostLikely,
        Self::Trivia,
        Self::EightBall,
        Self::Rate,
        Self::Choose,
        Self::Reverse,
        Self::Joke,
        Self::Bored,
        Self::Fortune,
        Self::Ship,
        Self::Spin,
        Self::Emote,
        Self::PressF,
        Self::TriviaConfig,
        Self::Qotd,
    ];

    /// The umbrella, and the shared group under it.
    pub(crate) const fn location(self) -> (&'static Umbrella, Option<&'static str>) {
        match self {
            Self::Tod | Self::Nhie | Self::Wyr | Self::MostLikely | Self::Trivia => {
                (&PLAY, Some("party"))
            },
            Self::EightBall
            | Self::Rate
            | Self::Choose
            | Self::Reverse
            | Self::Joke
            | Self::Bored
            | Self::Fortune
            | Self::Ship
            | Self::Spin
            | Self::Emote
            | Self::PressF => (&FUN, None),
            Self::TriviaConfig | Self::Qotd => (&ADMIN, None),
        }
    }

    pub(crate) fn definition(self, rating: Rating) -> CreateCommandOption<'static> {
        match self {
            Self::Tod => tod::definition(),
            Self::Nhie => nhie::definition(),
            Self::Wyr => wyr::definition(),
            Self::MostLikely => most_likely::definition(),
            Self::Trivia => trivia::play_definition(),
            Self::TriviaConfig => trivia::config_definition(),
            Self::Spin => spin::definition(rating),
            Self::Ship => ship::definition(),
            Self::EightBall => oracle::eight_ball_definition(),
            Self::Rate => toys::rate_definition(),
            Self::Choose => toys::choose_definition(),
            Self::Reverse => toys::reverse_definition(),
            Self::PressF => press_f::definition(),
            Self::Joke => oracle::joke_definition(),
            Self::Bored => oracle::bored_definition(),
            Self::Fortune => oracle::fortune_definition(),
            Self::Qotd => qotd::definition(),
            Self::Emote => emote::definition(rating),
        }
    }

    pub(crate) fn metadata(self) -> CommandMetadata {
        match self {
            Self::Emote => CommandMetadata {
                cooldown: Some(
                    Cooldown::new(EMOTE_COOLDOWN, CooldownScope::GuildUser)
                        .release_on_error(),
                ),
                ..CommandMetadata::default()
            },
            Self::TriviaConfig | Self::Qotd => CommandMetadata {
                required_perms: Permissions::MANAGE_GUILD,
                ..CommandMetadata::default()
            },
            Self::Tod
            | Self::Nhie
            | Self::Wyr
            | Self::MostLikely
            | Self::Trivia
            | Self::Spin
            | Self::Ship
            | Self::EightBall
            | Self::Rate
            | Self::Choose
            | Self::Reverse
            | Self::PressF
            | Self::Joke
            | Self::Bored
            | Self::Fortune => CommandMetadata::default(),
        }
    }
}

pub(crate) async fn run_fragment(
    fragment: Fragment,
    state: &PartyState,
    cx: &InvocationCtx<'_>,
) -> Result<()> {
    match fragment {
        Fragment::Tod => tod::run(state, cx).await,
        Fragment::Nhie => nhie::run(state, cx).await,
        Fragment::Wyr => wyr::run(state, cx).await,
        Fragment::MostLikely => most_likely::run(state, cx).await,
        Fragment::Trivia => trivia::play::run(state, cx, cx.options()).await,
        Fragment::TriviaConfig => trivia::config::run(state, cx).await,
        Fragment::Spin => spin::run(state, cx).await,
        Fragment::Ship => ship::run(state, cx).await,
        Fragment::EightBall => oracle::eight_ball(state, cx).await,
        Fragment::Rate => toys::rate(state, cx).await,
        Fragment::Choose => toys::choose(state, cx).await,
        Fragment::Reverse => toys::reverse(state, cx).await,
        Fragment::PressF => press_f::run(state, cx).await,
        Fragment::Joke => oracle::joke(state, cx).await,
        Fragment::Bored => oracle::bored(state, cx).await,
        Fragment::Fortune => oracle::fortune(state, cx).await,
        Fragment::Qotd => qotd::run(state, cx).await,
        Fragment::Emote => emote::run(state, cx).await,
    }
}

pub(crate) async fn run_autocomplete(
    fragment: Fragment,
    state: &PartyState,
    cx: &AutocompleteCtx<'_>,
) -> Result<()> {
    if fragment == Fragment::Emote {
        emote::autocomplete(state, cx).await
    } else if fragment == Fragment::Trivia {
        trivia::play::autocomplete(cx).await
    } else {
        Ok(())
    }
}

pub(crate) async fn run_component(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
) -> Result<()> {
    let id: PartyId = cx.interaction.data.custom_id.parse()?;
    match id {
        PartyId::Tod(pick) | PartyId::TodSkip(pick) => {
            tod::pick(state, cx, pick).await
        },
        PartyId::TodRandom => tod::random(state, cx).await,
        PartyId::Nhie { round, have } => nhie::vote(state, cx, round, have).await,
        PartyId::NhieNext => nhie::next(state, cx).await,
        PartyId::Wyr { round, option } => wyr::vote(state, cx, round, option).await,
        PartyId::WyrNext => wyr::next(state, cx).await,
        PartyId::MostLikelyJoin { round } => {
            most_likely::join(state, cx, round).await
        },
        PartyId::MostLikelyStart { round } => {
            most_likely::start(state, cx, round).await
        },
        PartyId::MostLikelyVote { round } => {
            most_likely::vote(state, cx, round).await
        },
        PartyId::TriviaAnswer { round, choice } => {
            trivia::answer::choice(state, cx, round, choice).await
        },
        PartyId::TriviaOpen { round } => trivia::answer::open(cx, round).await,
        PartyId::TriviaReveal { round } => {
            trivia::reveal::reveal_button(state, cx, round).await
        },
        PartyId::TriviaNext { round } => {
            trivia::reveal::next(state, cx, round).await
        },
        PartyId::TriviaMark { round, user, correct } => {
            trivia::reveal::mark(state, cx, round, user, correct).await
        },
        PartyId::SpinAgain => spin::again(state, cx).await,
        PartyId::PressF { round } => press_f::pay(state, cx, round).await,
        PartyId::EmoteReport => emote::report_button(state, cx).await,
        PartyId::TriviaAnswerModal { .. } | PartyId::TriviaAddModal => Err(
            PartyError::InvalidCustomId(cx.interaction.data.custom_id.to_string()),
        ),
    }
}

pub(crate) async fn run_modal(state: &PartyState, cx: &ModalCtx<'_>) -> Result<()> {
    let id: PartyId = cx.interaction.data.custom_id.parse()?;
    match id {
        PartyId::TriviaAnswerModal { round } => {
            trivia::answer::open_submit(state, cx, round).await
        },
        PartyId::TriviaAddModal => trivia::config::add_modal_submit(state, cx).await,
        PartyId::Tod(_)
        | PartyId::TodRandom
        | PartyId::TodSkip(_)
        | PartyId::Nhie { .. }
        | PartyId::NhieNext
        | PartyId::Wyr { .. }
        | PartyId::WyrNext
        | PartyId::MostLikelyJoin { .. }
        | PartyId::MostLikelyStart { .. }
        | PartyId::MostLikelyVote { .. }
        | PartyId::TriviaAnswer { .. }
        | PartyId::TriviaOpen { .. }
        | PartyId::TriviaReveal { .. }
        | PartyId::TriviaNext { .. }
        | PartyId::TriviaMark { .. }
        | PartyId::SpinAgain
        | PartyId::PressF { .. }
        | PartyId::EmoteReport => Err(PartyError::InvalidCustomId(
            cx.interaction.data.custom_id.to_string(),
        )),
    }
}

fn subcommand(
    name: &'static str,
    description: &'static str,
) -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::SubCommand, name, description)
}

fn guild_id(guild: Option<GuildId>) -> Result<i64> {
    guild.map(|guild| as_i64(guild.get())).ok_or(PartyError::GuildOnly)
}

pub(crate) fn base_embed(state: &PartyState, title: &str) -> CreateEmbed<'static> {
    CreateEmbed::new().title(title.to_owned()).colour(state.voice.colour)
}

/// Answers a command with a game's first message.
async fn post(
    cx: &InvocationCtx<'_>,
    deferred: bool,
    embed: CreateEmbed<'static>,
    components: Vec<CreateComponent<'static>>,
) -> Result<Message> {
    let http = &cx.ctx.http;
    if deferred {
        let edit =
            EditInteractionResponse::new().embed(embed).components(components);
        return Ok(cx.interaction.edit_response(http, edit).await?);
    }
    reply::<PartyError>(http, cx.interaction, embed, components).await?;
    Ok(cx.interaction.get_response(http).await?)
}

async fn edit_round_message(
    http: &Http,
    at: RoundMessage,
    embed: CreateEmbed<'static>,
    components: Vec<CreateComponent<'static>>,
) -> Result<()> {
    let edited = edit_if_present(
        http,
        GenericChannelId::new(at.channel_id),
        MessageId::new(at.message_id),
        EditMessage::new().embed(embed).components(components),
    )
    .await?;
    if !edited {
        tracing::debug!(message_id = at.message_id, "party round message is gone");
    }
    Ok(())
}
