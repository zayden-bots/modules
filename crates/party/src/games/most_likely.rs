use futures::stream::{self, StreamExt};
use serenity::all::{
    ButtonStyle,
    ComponentInteractionDataKind,
    CreateActionRow,
    CreateCommandOption,
    CreateComponent,
    CreateEmbed,
    CreateSelectMenu,
    CreateSelectMenuKind,
    CreateSelectMenuOption,
    GuildId,
    Http,
    UserId,
};
use zayden_app::tasks::Task;
use zayden_core::text::truncate;
use zayden_core::{
    ComponentCtx,
    InvocationCtx,
    TaskCtx,
    after_now,
    as_i64,
    button,
    button_row,
    display_name,
    update,
};

use super::{base_embed, edit_round_message, post, subcommand};
use crate::custom_id::PartyId;
use crate::draw;
use crate::error::{PartyError, Result, RoundError};
use crate::gathering::attendees;
use crate::kind::PromptKind;
use crate::round::most_likely::{MAX_PLAYERS, MostLikely, Phase, Player, Standing};
use crate::state::PartyState;
use crate::tasks::{
    self,
    MOST_LIKELY_CLOSE,
    MOST_LIKELY_JOIN,
    MOST_LIKELY_VOTE,
    RoundMessage,
};

const LOOKUPS: usize = 5;

type Rendered = (CreateEmbed<'static>, Vec<CreateComponent<'static>>);

enum Step {
    Voting(MostLikely),
    Closed(MostLikely, Vec<Standing>),
    Nothing,
}

enum Outcome {
    Open(MostLikely),
    Closed(MostLikely, Vec<Standing>),
}

pub(super) fn definition() -> CreateCommandOption<'static> {
    subcommand("mostlikely", "Vote on who's most likely to...")
}

fn header(state: &PartyState, r: &MostLikely) -> CreateEmbed<'static> {
    let body = r.body.trim_end_matches(['?', '.']);
    base_embed(state, state.voice.most_likely_title)
        .description(format!("Who's most likely to **{body}**?"))
}

fn player_mentions(r: &MostLikely) -> String {
    r.players().iter().map(|p| format!("<@{}>", p.id)).collect::<Vec<_>>().join(" ")
}

fn render_joining(state: &PartyState, round: u64, r: &MostLikely) -> Rendered {
    let embed = header(state, r)
        .field(
            format!("Players ({}/{MAX_PLAYERS})", r.players().len()),
            player_mentions(r),
            false,
        )
        .field("Voting starts", format!("<t:{}:R>", r.deadline.as_second()), false);
    let buttons = vec![
        button(PartyId::MostLikelyJoin { round }, "Join", ButtonStyle::Success),
        button(
            PartyId::MostLikelyStart { round },
            "Start vote",
            ButtonStyle::Primary,
        ),
    ];
    (embed, vec![button_row(buttons)])
}

fn render_voting(state: &PartyState, round: u64, r: &MostLikely) -> Rendered {
    let embed = header(state, r)
        .field("Players", player_mentions(r), false)
        .field("Votes", format!("{}/{}", r.votes_cast(), r.players().len()), true)
        .field("Closes", format!("<t:{}:R>", r.deadline.as_second()), true);
    let options: Vec<CreateSelectMenuOption<'static>> = r
        .players()
        .iter()
        .map(|p| {
            CreateSelectMenuOption::new(
                truncate(&p.name, 100, "…"),
                p.id.to_string(),
            )
        })
        .collect();
    let menu = CreateSelectMenu::new(
        PartyId::MostLikelyVote { round }.to_string(),
        CreateSelectMenuKind::String { options: options.into() },
    )
    .placeholder("Vote for a player");
    (embed, vec![CreateComponent::ActionRow(CreateActionRow::select_menu(menu))])
}

fn render_closed(
    state: &PartyState,
    r: &MostLikely,
    standings: &[Standing],
) -> Rendered {
    let top = standings.iter().map(|s| s.votes).max().unwrap_or(0);
    let results = if top == 0 {
        "Nobody voted.".to_owned()
    } else {
        standings
            .iter()
            .map(|s| {
                let crown = if s.votes == top { "👑 " } else { "" };
                format!("{crown}<@{}> — {}", s.player.id, s.votes)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut embed = header(state, r);
    if r.players().len() < 2 {
        embed = embed.description(format!(
            "Who's most likely to **{}**?\nNot enough players joined.",
            r.body.trim_end_matches(['?', '.'])
        ));
    }
    (embed.field("Results", results, false), Vec::new())
}

fn render_expired(state: &PartyState) -> Rendered {
    (
        base_embed(state, state.voice.most_likely_title)
            .description("This round expired."),
        Vec::new(),
    )
}

/// The vote lists players by name, so each one is looked up; whoever left the
/// server is dropped.
async fn players(http: &Http, guild: GuildId, users: Vec<UserId>) -> Vec<Player> {
    stream::iter(users)
        .map(|user| async move {
            match http.get_member(guild, user).await {
                Ok(member) if member.user.bot() => None,
                Ok(member) => Some(Player {
                    id: user.get(),
                    name: member.display_name().to_owned(),
                }),
                Err(error) => {
                    tracing::debug!(?error, %user, "attendee lookup failed");
                    None
                },
            }
        })
        .buffered(LOOKUPS)
        .filter_map(async |player| player)
        .collect()
        .await
}

pub(super) async fn run(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = cx.interaction.guild_id.ok_or(PartyError::GuildOnly)?;
    let (app, slot) = (cx.me.application_i64(), cx.me.slot);
    let prompt = draw::draw(
        state,
        &cx.app.db,
        as_i64(guild.get()),
        slot,
        PromptKind::MostLikely,
    )
    .await?;

    let mut present =
        attendees(&cx.app, &cx.caps, guild, slot, cx.interaction.channel_id).await;
    present.retain(|user| *user != cx.interaction.user.id);
    present.truncate(MAX_PLAYERS - 1);
    let deferred = !present.is_empty();
    if deferred {
        cx.interaction.defer(&cx.ctx.http).await?;
    }
    let present = players(&cx.ctx.http, guild, present).await;

    let nick = cx.interaction.member.as_ref().and_then(|m| m.nick.as_deref());
    let host = Player {
        id: cx.interaction.user.id.get(),
        name: display_name(&cx.interaction.user, nick).to_owned(),
    };
    let deadline = after_now(MOST_LIKELY_JOIN);
    let mut round = MostLikely::new(prompt.id, prompt.body, host, deadline);
    round.seat(present);
    let id = state.most_likely.insert(round.clone());
    let (embed, components) = render_joining(state, id, &round);
    let message = post(cx, deferred, embed, components).await?;
    let at = RoundMessage {
        round: id,
        channel_id: message.channel_id.get(),
        message_id: message.id.get(),
    };
    tasks::schedule(&cx.app.db, app, MOST_LIKELY_CLOSE, at, deadline).await
}

fn clicker(cx: &ComponentCtx<'_>) -> Player {
    let nick = cx.interaction.member.as_ref().and_then(|m| m.nick.as_deref());
    Player {
        id: cx.interaction.user.id.get(),
        name: display_name(&cx.interaction.user, nick).to_owned(),
    }
}

pub(super) async fn join(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round: u64,
) -> Result<()> {
    let player = clicker(cx);
    let outcome = state
        .most_likely
        .with(round, |r| {
            if r.phase() == Phase::Closed {
                let standings = r.close();
                return Ok(Outcome::Closed(r.clone(), standings));
            }
            r.join(player)?;
            Ok::<_, RoundError>(Outcome::Open(r.clone()))
        })
        .ok_or(RoundError::Ended)??;
    let (embed, components) = match outcome {
        Outcome::Open(snapshot) => render_joining(state, round, &snapshot),
        Outcome::Closed(snapshot, standings) => {
            render_closed(state, &snapshot, &standings)
        },
    };
    update(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn start(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round: u64,
) -> Result<()> {
    let user = cx.interaction.user.id.get();
    let deadline = after_now(MOST_LIKELY_VOTE);
    let outcome = state
        .most_likely
        .with(round, |r| {
            if r.phase() == Phase::Closed {
                let standings = r.close();
                return Ok(Outcome::Closed(r.clone(), standings));
            }
            r.start(user)?;
            r.deadline = deadline;
            Ok::<_, RoundError>(Outcome::Open(r.clone()))
        })
        .ok_or(RoundError::Ended)??;
    let (embed, components) = match outcome {
        Outcome::Open(snapshot) => {
            let at = RoundMessage {
                round,
                channel_id: cx.interaction.message.channel_id.get(),
                message_id: cx.interaction.message.id.get(),
            };
            tasks::schedule(
                &cx.app.db,
                cx.me.application_i64(),
                MOST_LIKELY_CLOSE,
                at,
                deadline,
            )
            .await?;
            render_voting(state, round, &snapshot)
        },
        Outcome::Closed(snapshot, standings) => {
            render_closed(state, &snapshot, &standings)
        },
    };
    update(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn vote(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round: u64,
) -> Result<()> {
    let ComponentInteractionDataKind::StringSelect { values } =
        &cx.interaction.data.kind
    else {
        return Err(RoundError::InvalidTarget.into());
    };
    let target: u64 = values
        .first()
        .and_then(|value| value.parse().ok())
        .ok_or(RoundError::InvalidTarget)?;
    let voter = cx.interaction.user.id.get();

    let (outcome, just_closed) = state
        .most_likely
        .with(round, |r| {
            if r.phase() == Phase::Closed {
                let standings = r.close();
                return Ok((Outcome::Closed(r.clone(), standings), false));
            }
            r.vote(voter, target)?;
            if r.all_voted() {
                let standings = r.close();
                return Ok((Outcome::Closed(r.clone(), standings), true));
            }
            Ok::<_, RoundError>((Outcome::Open(r.clone()), false))
        })
        .ok_or(RoundError::Ended)??;

    if just_closed {
        tasks::cancel(&cx.app.db, cx.me.application_i64(), MOST_LIKELY_CLOSE, round)
            .await?;
    }
    let (embed, components) = match outcome {
        Outcome::Open(snapshot) => render_voting(state, round, &snapshot),
        Outcome::Closed(snapshot, standings) => {
            render_closed(state, &snapshot, &standings)
        },
    };
    update(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(crate) async fn run_task(
    state: &PartyState,
    cx: &TaskCtx<'_>,
    task: &Task,
) -> Result<()> {
    let at: RoundMessage = task.payload()?;
    let deadline = after_now(MOST_LIKELY_VOTE);
    let step = state.most_likely.with(at.round, |r| {
        if jiff::Timestamp::now() < r.deadline {
            return Ok(Step::Nothing);
        }
        match r.phase() {
            Phase::Joining => match r.force_start() {
                Ok(()) => {
                    r.deadline = deadline;
                    Ok(Step::Voting(r.clone()))
                },
                Err(RoundError::NotEnoughPlayers) => {
                    let standings = r.close();
                    Ok(Step::Closed(r.clone(), standings))
                },
                Err(error) => Err(error),
            },
            Phase::Voting => {
                let standings = r.close();
                Ok(Step::Closed(r.clone(), standings))
            },
            Phase::Closed => Ok(Step::Nothing),
        }
    });

    let Some(step) = step else {
        let (embed, components) = render_expired(state);
        return edit_round_message(&cx.ctx.http, at, embed, components).await;
    };

    match step? {
        Step::Voting(snapshot) => {
            tasks::schedule(
                &cx.app.db,
                cx.me.application_i64(),
                MOST_LIKELY_CLOSE,
                at,
                deadline,
            )
            .await?;
            let (embed, components) = render_voting(state, at.round, &snapshot);
            edit_round_message(&cx.ctx.http, at, embed, components).await
        },
        Step::Closed(snapshot, standings) => {
            let (embed, components) = render_closed(state, &snapshot, &standings);
            edit_round_message(&cx.ctx.http, at, embed, components).await
        },
        Step::Nothing => Ok(()),
    }
}
