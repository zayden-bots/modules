use serenity::all::{
    ButtonStyle,
    CreateCommand,
    CreateComponent,
    CreateEmbed,
    CreateInteractionResponseFollowup,
};
use zayden_app::tasks::Task;
use zayden_core::{
    ComponentCtx,
    InvocationCtx,
    TaskCtx,
    after_now,
    button,
    button_row,
    guild_command,
    mentions,
    reply,
    update,
};

use super::{base_embed, edit_round_message, guild_id};
use crate::custom_id::PartyId;
use crate::draw;
use crate::error::{PartyError, Result, RoundError};
use crate::kind::PromptKind;
use crate::round::trivia::{Question, Reveal, TriviaSession};
use crate::state::PartyState;
use crate::tasks::{self, RoundMessage, TRIVIA_ANSWER, TRIVIA_CLOSE};

type Rendered = (CreateEmbed<'static>, Vec<CreateComponent<'static>>);

enum Outcome {
    Open(TriviaSession),
    Revealed(TriviaSession, Reveal),
}

pub(super) fn definition() -> CreateCommand<'static> {
    guild_command("trivia", "Answer a trivia question.")
}

fn letter(index: usize) -> &'static str {
    ["A", "B", "C", "D"].get(index).copied().unwrap_or("?")
}

fn title(state: &PartyState, session: &TriviaSession) -> String {
    format!("{} · Round {}", state.voice.trivia_title, session.round_no())
}

fn render_question(state: &PartyState, round: u64, s: &TriviaSession) -> Rendered {
    let question = s.question();
    let choices = question
        .choices
        .iter()
        .enumerate()
        .map(|(i, choice)| format!("**{}.** {choice}", letter(i)))
        .collect::<Vec<_>>()
        .join("\n");
    let embed = base_embed(state, &title(state, s))
        .description(format!("{}\n\n{choices}", question.body))
        .field("Answered", s.answered().to_string(), true)
        .field("Reveal", format!("<t:{}:R>", s.deadline.as_second()), true);

    let mut buttons: Vec<_> = (0..question.choices.len())
        .map(|choice| {
            button(
                PartyId::TriviaAnswer { round, choice },
                letter(choice),
                ButtonStyle::Primary,
            )
        })
        .collect();
    buttons.push(button(
        PartyId::TriviaReveal { round },
        "Reveal",
        ButtonStyle::Secondary,
    ));
    (embed, vec![button_row(buttons)])
}

fn render_reveal(
    state: &PartyState,
    round: u64,
    s: &TriviaSession,
    reveal: &Reveal,
) -> Rendered {
    let question = s.question();
    let choices = question
        .choices
        .iter()
        .enumerate()
        .map(|(i, choice)| {
            let mark = if i == reveal.answer { " ✅" } else { "" };
            format!("**{}.** {choice}{mark}", letter(i))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let correct = if reveal.correct.is_empty() {
        "Nobody got it.".to_owned()
    } else {
        mentions(&reveal.correct, 30)
    };
    let scoreboard = s
        .scoreboard()
        .into_iter()
        .take(10)
        .map(|(user, score)| format!("<@{user}> — {score}"))
        .collect::<Vec<_>>()
        .join("\n");
    let scoreboard = if scoreboard.is_empty() { "-".to_owned() } else { scoreboard };

    let embed = base_embed(state, &title(state, s))
        .description(format!("{}\n\n{choices}", question.body))
        .field("Correct", correct, false)
        .field("Scoreboard", scoreboard, false);
    let buttons = vec![button(
        PartyId::TriviaNext { round },
        "Next question",
        ButtonStyle::Primary,
    )];
    (embed, vec![button_row(buttons)])
}

fn render_expired(state: &PartyState) -> Rendered {
    (
        base_embed(state, state.voice.trivia_title)
            .description("This round expired."),
        Vec::new(),
    )
}

async fn draw_question(
    state: &PartyState,
    pool: &sqlx::PgPool,
    guild: i64,
    app: i64,
) -> Result<Question> {
    let prompt = draw::draw(state, pool, guild, app, PromptKind::Trivia).await?;
    let trivia = prompt.trivia.ok_or(PartyError::InvalidTrivia)?;
    Ok(Question {
        prompt_id: prompt.id,
        body: prompt.body,
        choices: trivia.choices,
        answer: trivia.answer,
    })
}

pub(super) async fn run(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let app = cx.me.application_i64();
    let question = draw_question(state, &cx.app.db, guild, app).await?;

    let deadline = after_now(TRIVIA_ANSWER);
    let session =
        TriviaSession::new(cx.interaction.user.id.get(), question, deadline);
    let id = state.trivia.insert(session.clone());
    let (embed, components) = render_question(state, id, &session);
    reply::<PartyError>(&cx.ctx.http, cx.interaction, embed, components).await?;

    let message = cx.interaction.get_response(&cx.ctx.http).await?;
    let at = RoundMessage {
        round: id,
        channel_id: message.channel_id.get(),
        message_id: message.id.get(),
    };
    tasks::schedule(&cx.app.db, app, TRIVIA_CLOSE, at, deadline).await
}

pub(super) async fn answer(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round: u64,
    choice: usize,
) -> Result<()> {
    let user = cx.interaction.user.id.get();
    let outcome = state
        .trivia
        .with(round, |s| {
            if s.is_closed()
                && let Some(reveal) = s.last_reveal()
            {
                return Ok(Outcome::Revealed(s.clone(), reveal.clone()));
            }
            s.answer(user, choice)?;
            Ok::<_, RoundError>(Outcome::Open(s.clone()))
        })
        .ok_or(RoundError::Ended)??;
    let snapshot = match outcome {
        Outcome::Revealed(snapshot, reveal) => {
            let (embed, components) =
                render_reveal(state, round, &snapshot, &reveal);
            return update(&cx.ctx.http, cx.interaction, embed, components).await;
        },
        Outcome::Open(snapshot) => snapshot,
    };
    let (embed, components) = render_question(state, round, &snapshot);
    update::<PartyError>(&cx.ctx.http, cx.interaction, embed, components).await?;

    cx.interaction
        .create_followup(
            &cx.ctx.http,
            CreateInteractionResponseFollowup::new()
                .ephemeral(true)
                .content(format!("Locked in: {}.", letter(choice))),
        )
        .await?;
    Ok(())
}

pub(super) async fn reveal(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round: u64,
) -> Result<()> {
    let user = cx.interaction.user.id.get();
    let (snapshot, reveal, fresh) = state
        .trivia
        .with(round, |s| {
            if s.host != user {
                return Err(RoundError::NotHost);
            }
            if s.is_closed()
                && let Some(reveal) = s.last_reveal()
            {
                return Ok((s.clone(), reveal.clone(), false));
            }
            let reveal = s.reveal().ok_or(RoundError::Ended)?;
            Ok((s.clone(), reveal, true))
        })
        .ok_or(RoundError::Ended)??;
    if fresh {
        tasks::cancel(&cx.app.db, cx.me.application_i64(), TRIVIA_CLOSE, round)
            .await?;
    }
    let (embed, components) = render_reveal(state, round, &snapshot, &reveal);
    update(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn next(
    state: &PartyState,
    cx: &ComponentCtx<'_>,
    round: u64,
) -> Result<()> {
    let user = cx.interaction.user.id.get();
    let current = state
        .trivia
        .with(round, |s| {
            if s.host != user {
                return Err(RoundError::NotHost);
            }
            Ok(if s.is_closed() { None } else { Some(s.clone()) })
        })
        .ok_or(RoundError::Ended)??;
    if let Some(snapshot) = current {
        let (embed, components) = render_question(state, round, &snapshot);
        return update(&cx.ctx.http, cx.interaction, embed, components).await;
    }

    let guild = guild_id(cx.interaction.guild_id)?;
    let app = cx.me.application_i64();
    let question = draw_question(state, &cx.app.db, guild, app).await?;
    let deadline = after_now(TRIVIA_ANSWER);
    let (advanced, snapshot) = state
        .trivia
        .with(round, |s| (s.next(question, deadline), s.clone()))
        .ok_or(RoundError::Ended)?;
    match advanced {
        Ok(()) => {
            let at = RoundMessage {
                round,
                channel_id: cx.interaction.message.channel_id.get(),
                message_id: cx.interaction.message.id.get(),
            };
            tasks::schedule(&cx.app.db, app, TRIVIA_CLOSE, at, deadline).await?;
        },
        Err(RoundError::NotRevealed) => {},
        Err(error) => return Err(error.into()),
    }
    let (embed, components) = render_question(state, round, &snapshot);
    update(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(crate) async fn run_task(
    state: &PartyState,
    cx: &TaskCtx<'_>,
    task: &Task,
) -> Result<()> {
    let at: RoundMessage = task.payload()?;
    let outcome = state.trivia.with(at.round, |s| {
        if jiff::Timestamp::now() < s.deadline {
            return None;
        }
        s.reveal().map(|reveal| (s.clone(), reveal))
    });

    let Some(outcome) = outcome else {
        let (embed, components) = render_expired(state);
        return edit_round_message(&cx.ctx.http, at, embed, components).await;
    };
    let Some((snapshot, reveal)) = outcome else {
        return Ok(());
    };
    let (embed, components) = render_reveal(state, at.round, &snapshot, &reveal);
    edit_round_message(&cx.ctx.http, at, embed, components).await
}
