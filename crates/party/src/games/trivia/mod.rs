pub(crate) mod answer;
pub(crate) mod backfill;
pub(crate) mod config;
mod modal;
pub(crate) mod play;
mod render;
pub(crate) mod reveal;
mod review;
mod view;

use serenity::all::{CommandOptionType, CreateCommandOption, GuildId};
use zayden_core::as_i64;

use super::subcommand;
use crate::error::{Result, RoundError};
use crate::trivia::{REVEAL_CHOICES, Round};

fn ensure_bound(round: &Round, guild: Option<GuildId>, app: i64) -> Result<()> {
    let same_guild =
        guild.is_some_and(|guild| as_i64(guild.get()) == round.guild_id);
    if same_guild && round.application_id == app {
        Ok(())
    } else {
        Err(RoundError::Ended.into())
    }
}

fn reveal_option(
    name: &'static str,
    description: &'static str,
) -> CreateCommandOption<'static> {
    REVEAL_CHOICES.iter().fold(
        CreateCommandOption::new(CommandOptionType::Integer, name, description),
        |option, (label, secs)| option.add_int_choice(*label, i64::from(*secs)),
    )
}

pub(crate) fn play_definition() -> CreateCommandOption<'static> {
    subcommand("trivia", "Start a trivia round.")
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "source",
                "Where the questions come from (party questions by default)",
            )
            .set_autocomplete(true),
        )
        .add_sub_option(reveal_option("reveal", "How long players have to answer"))
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "custom",
                "Your own one-off question (staff only)",
            )
            .max_length(500),
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "answer",
                "Correct answer to your custom question (omit for staff review)",
            )
            .max_length(100),
        )
}

pub(crate) fn config_definition() -> CreateCommandOption<'static> {
    CreateCommandOption::new(
        CommandOptionType::SubCommandGroup,
        "trivia",
        "Set up trivia.",
    )
    .add_sub_option(subcommand("show", "Show the trivia settings."))
    .add_sub_option(
        subcommand("reveal", "Set the default reveal time.")
            .add_sub_option(reveal_option("duration", "Reveal time").required(true)),
    )
    .add_sub_option(
        subcommand("review-channel", "Where answers needing review are posted.")
            .add_sub_option(CreateCommandOption::new(
                CommandOptionType::Channel,
                "channel",
                "Channel (omit to clear)",
            )),
    )
    .add_sub_option(
        subcommand(
            "review-correct",
            "Also post auto-correct answers to the review channel.",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Boolean,
                "enabled",
                "Post auto-correct answers",
            )
            .required(true),
        ),
    )
    .add_sub_option(subcommand("question-add", "Add a custom trivia question."))
    .add_sub_option(
        subcommand("questions", "List custom trivia questions.").add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "page",
                "Page number",
            )
            .min_int_value(1),
        ),
    )
    .add_sub_option(
        subcommand("question-disable", "Turn off a custom question.")
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "id",
                    "Question id",
                )
                .required(true),
            ),
    )
}
