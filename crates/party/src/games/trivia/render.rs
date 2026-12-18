use serenity::all::{ButtonStyle, CreateComponent, CreateEmbed, CreateEmbedFooter};
use zayden_core::{as_u64, button, button_row, escape_markdown, mentions};

use crate::custom_id::PartyId;
use crate::games::base_embed;
use crate::prompt::Trivia;
use crate::state::PartyState;
use crate::trivia::leaderboard::Page;
use crate::trivia::{Answer, Period, Round, Verdict};

pub(crate) type Rendered = (CreateEmbed<'static>, Vec<CreateComponent<'static>>);

const FIELD_LIMIT: usize = 1024;
const DESCRIPTION_LIMIT: usize = 4096;

pub(crate) fn letter(index: usize) -> &'static str {
    ["A", "B", "C", "D"].get(index).copied().unwrap_or("?")
}

fn clip(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(limit.saturating_sub(1)).collect();
    clipped.push('…');
    clipped
}

fn field(text: &str) -> String {
    clip(text, FIELD_LIMIT)
}

fn description(text: &str) -> String {
    clip(text, DESCRIPTION_LIMIT)
}

fn shown(round: &Round, text: &str) -> String {
    if round.question.prompt_id.is_none() {
        escape_markdown(text)
    } else {
        text.to_owned()
    }
}

fn title(state: &PartyState, round: &Round) -> String {
    format!("{} · Round {}", state.voice.trivia_title, round.round_no)
}

pub(crate) fn render_question(
    state: &PartyState,
    round: &Round,
    answered: i64,
) -> Rendered {
    let mut text = shown(round, &round.question.body);
    if let Trivia::Choice { choices, .. } = &round.question.format {
        let listed = choices
            .iter()
            .enumerate()
            .map(|(i, choice)| {
                format!("**{}.** {}", letter(i), shown(round, choice))
            })
            .collect::<Vec<_>>()
            .join("\n");
        text = format!("{text}\n\n{listed}");
    }
    let embed = base_embed(state, &title(state, round))
        .description(description(&text))
        .field("Answered", field(&answered.to_string()), true)
        .field(
            "Reveal",
            field(&format!("<t:{}:R>", round.deadline.as_second())),
            true,
        );

    let mut buttons = match &round.question.format {
        Trivia::Choice { choices, .. } => (0..choices.len())
            .map(|choice| {
                button(
                    PartyId::TriviaAnswer { round: round.id, choice },
                    letter(choice),
                    ButtonStyle::Primary,
                )
            })
            .collect(),
        Trivia::Open { .. } => vec![button(
            PartyId::TriviaOpen { round: round.id },
            "Answer",
            ButtonStyle::Primary,
        )],
    };
    buttons.push(button(
        PartyId::TriviaReveal { round: round.id },
        "Reveal",
        ButtonStyle::Secondary,
    ));
    (embed, vec![button_row(buttons)])
}

pub(crate) fn render_reveal(
    state: &PartyState,
    round: &Round,
    answers: &[Answer],
    scores: &[(i64, i64)],
) -> Rendered {
    let body = shown(round, &round.question.body);
    let text = match &round.question.format {
        Trivia::Choice { choices, answer } => {
            let listed = choices
                .iter()
                .enumerate()
                .map(|(i, choice)| {
                    let mark = if i == *answer { " ✅" } else { "" };
                    format!("**{}.** {}{mark}", letter(i), shown(round, choice))
                })
                .collect::<Vec<_>>()
                .join("\n");
            format!("{body}\n\n{listed}")
        },
        Trivia::Open { accepted } => {
            format!("{body}\n\nAccepted: {}", accepted_text(round, accepted))
        },
    };

    let correct: Vec<u64> = answers
        .iter()
        .filter(|answer| answer.verdict == Verdict::Correct)
        .map(|answer| as_u64(answer.user_id))
        .collect();
    let correct = if correct.is_empty() {
        "Nobody got it.".to_owned()
    } else {
        mentions(&correct, 30)
    };
    let pending =
        answers.iter().filter(|answer| answer.verdict == Verdict::Pending).count();
    let scoreboard = scores
        .iter()
        .take(10)
        .map(|(user, score)| format!("<@{user}> — {score}"))
        .collect::<Vec<_>>()
        .join("\n");
    let scoreboard = if scoreboard.is_empty() { "-".to_owned() } else { scoreboard };

    let mut embed = base_embed(state, &title(state, round))
        .description(description(&text))
        .field("Correct", field(&correct), false);
    if pending > 0 {
        embed = embed.field("Awaiting review", field(&pending.to_string()), true);
    }
    let embed = embed.field("Scoreboard", field(&scoreboard), false);
    let buttons = vec![button(
        PartyId::TriviaNext { round: round.id },
        "Next question",
        ButtonStyle::Primary,
    )];
    (embed, vec![button_row(buttons)])
}

fn accepted_text(round: &Round, accepted: &[String]) -> String {
    if accepted.is_empty() {
        return "None, staff review".to_owned();
    }
    accepted
        .iter()
        .map(|answer| shown(round, answer))
        .collect::<Vec<_>>()
        .join(" / ")
}

pub(crate) fn render_board(
    state: &PartyState,
    period: Period,
    page_no: u32,
    page: &Page,
) -> Rendered {
    let lines = page
        .entries
        .iter()
        .map(|entry| {
            format!("**#{}** <@{}> — {}", entry.rank, entry.user_id, entry.points)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let lines = if lines.is_empty() { "No points yet.".to_owned() } else { lines };

    let embed = base_embed(
        state,
        &format!("{} · {}", state.voice.trivia_title, period.label()),
    )
    .description(description(&lines))
    .footer(CreateEmbedFooter::new(format!("Page {}", page_no + 1)));
    let buttons = vec![
        button(
            PartyId::TriviaBoard { period, page: page_no.saturating_sub(1) },
            "◀",
            ButtonStyle::Secondary,
        )
        .disabled(page_no == 0),
        button(
            PartyId::TriviaBoard { period, page: page_no + 1 },
            "▶",
            ButtonStyle::Secondary,
        )
        .disabled(!page.has_next),
    ];
    (embed, vec![button_row(buttons)])
}

fn review_embed(round: &Round, sample: &str) -> CreateEmbed<'static> {
    let accepted = match &round.question.format {
        Trivia::Open { accepted } => accepted_text(round, accepted),
        Trivia::Choice { choices, answer } => {
            choices.get(*answer).map_or_default(|choice| shown(round, choice))
        },
    };
    CreateEmbed::new()
        .title("Trivia answer review")
        .field("Question", field(&shown(round, &round.question.body)), false)
        .field("Accepted", field(&accepted), false)
        .field("Answer", field(&escape_markdown(sample)), false)
}

pub(crate) fn render_review(round: &Round, sample: &str, users: &[i64]) -> Rendered {
    let ids: Vec<u64> = users.iter().map(|u| as_u64(*u)).collect();
    let embed = review_embed(round, sample).field(
        "Players",
        field(&mentions(&ids, 10)),
        true,
    );
    let buttons = users.first().map_or_else(Vec::new, |user| {
        vec![
            button(
                PartyId::TriviaMark { round: round.id, user: *user, correct: true },
                "Correct",
                ButtonStyle::Success,
            ),
            button(
                PartyId::TriviaMark { round: round.id, user: *user, correct: false },
                "Incorrect",
                ButtonStyle::Danger,
            ),
        ]
    });
    (embed, vec![button_row(buttons)])
}

pub(crate) fn render_review_correct(
    round: &Round,
    sample: &str,
    user: i64,
) -> Rendered {
    let embed = review_embed(round, sample)
        .description(description("Auto-marked correct"))
        .field("Players", field(&mentions(&[as_u64(user)], 10)), true);
    (embed, Vec::new())
}

pub(crate) fn render_review_auto(
    round: &Round,
    sample: &str,
    correct: bool,
) -> Rendered {
    let verdict = if correct { "correct" } else { "incorrect" };
    let embed = review_embed(round, sample)
        .description(description(&format!("Auto-marked {verdict} at reveal")));
    (embed, Vec::new())
}

pub(crate) fn render_winners(
    state: &PartyState,
    round: &Round,
    winners: &[u64],
    pending: usize,
) -> String {
    let mut text = if winners.is_empty() {
        format!("**{}**: nobody got it.", title(state, round))
    } else {
        format!("**{}** winners: {}", title(state, round), mentions(winners, 30))
    };
    if pending > 0 {
        text = format!("{text}\n{pending} answer(s) still awaiting staff review.");
    }
    text
}

pub(crate) fn render_review_done(
    round: &Round,
    sample: &str,
    correct: bool,
    staff: u64,
    already: bool,
) -> Rendered {
    let verdict = if correct { "correct" } else { "incorrect" };
    let line = if already {
        format!("Already marked {verdict}")
    } else {
        format!("Marked {verdict} by <@{staff}>")
    };
    let embed = review_embed(round, sample).description(description(&line));
    (embed, Vec::new())
}
