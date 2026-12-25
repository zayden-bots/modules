use contracts::{ActivityCx, activity};
use rand::RngExt;
use serenity::all::{
    ButtonStyle,
    Colour,
    CommandOptionType,
    ComponentInteractionDataKind,
    CreateActionRow,
    CreateCommandOption,
    CreateComponent,
    CreateEmbed,
    CreateSelectMenu,
    CreateSelectMenuKind,
    CreateSelectMenuOption,
};
use zayden_core::{
    ComponentCtx,
    InvocationCtx,
    as_i64,
    button,
    button_row,
    reply,
    update,
};

use crate::activity::game_won;
use crate::custom_id::{ArcadeId, HangmanAction, HangmanGame};
use crate::error::{ArcadeError, Result};
use crate::game::Game;
use crate::hangman::{self, MAX_WRONG, Status};
use crate::state::ArcadeState;
use crate::{scores, words};

type Rendered = (CreateEmbed<'static>, Vec<CreateComponent<'static>>);

#[derive(Debug, Clone, Copy)]
pub(crate) enum Ended {
    Won(i32),
    Lost,
    Quit,
}

pub(super) fn definition() -> CreateCommandOption<'static> {
    CreateCommandOption::new(
        CommandOptionType::SubCommand,
        "hangman",
        "Play a game of hangman.",
    )
}

fn letter_menu(
    game: HangmanGame,
    action: HangmanAction,
    placeholder: &'static str,
    letters: &[char],
) -> CreateComponent<'static> {
    let options: Vec<CreateSelectMenuOption<'static>> = letters
        .iter()
        .map(|letter| {
            CreateSelectMenuOption::new(
                letter.to_ascii_uppercase().to_string(),
                letter.to_string(),
            )
        })
        .collect();
    CreateComponent::ActionRow(CreateActionRow::SelectMenu(
        CreateSelectMenu::new(
            ArcadeId::Hangman { game, action }.to_string(),
            CreateSelectMenuKind::String { options: options.into() },
        )
        .placeholder(placeholder),
    ))
}

pub(crate) fn render(
    game: HangmanGame,
    word: &str,
    ended: Option<Ended>,
) -> Rendered {
    let wrong = hangman::wrong_count(word, game.guessed);
    let upper = word.to_ascii_uppercase();
    let over = ended.is_some();
    let footer = match ended {
        None => format!("Only <@{}> can guess.", game.player),
        Some(Ended::Won(points)) => {
            format!("🎉 <@{}> got it! **{upper}** (+{points})", game.player)
        },
        Some(Ended::Lost) => format!("💀 Out of lives. The word was **{upper}**."),
        Some(Ended::Quit) => format!("🏳️ Gave up. The word was **{upper}**."),
    };
    let embed = CreateEmbed::new()
        .title("Hangman")
        .colour(Colour::ORANGE)
        .description(format!(
            "```\n{}\n```\n**{}**\nWrong: {}\nLives: {}\n{footer}",
            hangman::gallows(wrong),
            hangman::masked(word, game.guessed),
            hangman::wrong_letters(word, game.guessed),
            MAX_WRONG.saturating_sub(wrong)
        ));
    if over {
        return (embed, Vec::new());
    }

    let mut components = Vec::new();
    let low = hangman::unguessed(game.guessed, 'a', 'm');
    if !low.is_empty() {
        components.push(letter_menu(
            game,
            HangmanAction::GuessLow,
            "Guess A–M",
            &low,
        ));
    }
    let high = hangman::unguessed(game.guessed, 'n', 'z');
    if !high.is_empty() {
        components.push(letter_menu(
            game,
            HangmanAction::GuessHigh,
            "Guess N–Z",
            &high,
        ));
    }
    components.push(button_row(vec![button(
        ArcadeId::Hangman { game, action: HangmanAction::Quit },
        "Give up",
        ButtonStyle::Danger,
    )]));
    (embed, components)
}

pub(super) async fn run(cx: &InvocationCtx<'_>) -> Result<()> {
    let list = words::hangman();
    if list.is_empty() {
        return Err(ArcadeError::NoWords);
    }
    let index = rand::rng().random_range(0..list.len());
    let word = list.get(index).ok_or(ArcadeError::NoWords)?;
    let game = HangmanGame {
        player: cx.interaction.user().id.get(),
        word: u16::try_from(index).ok().ok_or(ArcadeError::NoWords)?,
        guessed: 0,
    };
    let (embed, components) = render(game, word, None);
    reply(&cx.ctx.http, cx.interaction, embed, components).await
}

pub(super) async fn component(
    state: &ArcadeState,
    cx: &ComponentCtx<'_>,
    game: HangmanGame,
    action: HangmanAction,
) -> Result<()> {
    let user = cx.interaction.user().id.get();
    if user != game.player {
        return Err(ArcadeError::NotYourGame);
    }
    let word = words::hangman()
        .get(usize::from(game.word))
        .ok_or(ArcadeError::GameExpired)?;
    if hangman::status(word, game.guessed) != Status::Playing {
        return Err(ArcadeError::GameOver);
    }

    let http = &cx.ctx.http;
    let mut won = None;
    let (next, ended) = match action {
        HangmanAction::Quit => (game, Some(Ended::Quit)),
        HangmanAction::GuessLow | HangmanAction::GuessHigh => {
            let ComponentInteractionDataKind::StringSelect { values } =
                &cx.interaction.data.kind
            else {
                return Err(ArcadeError::NotALetter);
            };
            let mut chars = values.first().ok_or(ArcadeError::NotALetter)?.chars();
            let letter = chars.next().ok_or(ArcadeError::NotALetter)?;
            if chars.next().is_some() {
                return Err(ArcadeError::NotALetter);
            }
            let guessed = hangman::guess(word, game.guessed, letter)?;
            let next = HangmanGame { guessed, ..game };
            match hangman::status(word, guessed) {
                Status::Won { lives_left } => {
                    let points = hangman::points(lives_left);
                    let guild =
                        cx.interaction.guild_id.ok_or(ArcadeError::GuildOnly)?;
                    let message_id = cx.interaction.message.id.get();
                    if !state.hangman_wins.claim(message_id) {
                        return Err(ArcadeError::GameOver);
                    }
                    scores::award(
                        &cx.app.db,
                        &cx.caps,
                        cx.me.slot,
                        as_i64(guild.get()),
                        as_i64(user),
                        Game::Hangman,
                        points,
                    )
                    .await?;
                    won = Some(game_won(
                        guild,
                        cx.me.slot,
                        cx.interaction.user().id,
                        cx.interaction.channel_id,
                        message_id,
                    ));
                    (next, Some(Ended::Won(points)))
                },
                Status::Lost => (next, Some(Ended::Lost)),
                Status::Playing => (next, None),
            }
        },
    };
    let (embed, components) = render(next, word, ended);
    let updated = update(http, cx.interaction, embed, components).await;
    // The score is saved, so a failed reply doesn't cost the win.
    if let Some(won) = won {
        activity::emit(&ActivityCx { http, app: &cx.app, caps: &cx.caps }, &[won])
            .await;
    }
    updated
}
