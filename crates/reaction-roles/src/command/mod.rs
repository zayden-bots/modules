use serenity::all::{
    CommandInteraction,
    CommandOptionType,
    CreateCommandOption,
    EditInteractionResponse,
    GenericInteractionChannel,
    Http,
    ReactionType,
    ResolvedOption,
    UserId,
};
use sqlx::PgPool;
use zayden_core::{
    optional_option,
    parse_options,
    parse_subcommand,
    required_option,
};

mod add;

use crate::error::{ReactionRoleError, Result};

pub struct ReactionRoleCommand;

impl ReactionRoleCommand {
    pub async fn run(
        http: &Http,
        bot_id: UserId,
        interaction: &CommandInteraction,
        options: Vec<ResolvedOption<'_>>,
        pool: &PgPool,
    ) -> Result<()> {
        interaction.defer_ephemeral(http).await?;

        interaction.guild_id.ok_or(ReactionRoleError::MissingGuildId)?;
        let member = interaction
            .member
            .as_deref()
            .ok_or(ReactionRoleError::MissingGuildId)?;

        let (name, options) = parse_subcommand(options)?;
        let mut options = parse_options(options);

        let channel_id = optional_option(&mut options, "channel").map_or(
            interaction.channel_id,
            |channel: &GenericInteractionChannel| channel.id(),
        );

        let emoji: &str = required_option(&mut options, "emoji")?;

        let reaction = ReactionType::try_from(emoji)?;

        match name {
            "add" => {
                Self::add(http, bot_id, pool, member, channel_id, reaction, options)
                    .await?;
            },
            _ => {
                return Err(ReactionRoleError::Internal(format!(
                    "unexpected subcommand: {name}"
                )));
            },
        }

        interaction
            .edit_response(http, EditInteractionResponse::new().content("Success."))
            .await?;

        Ok(())
    }

    pub fn register<'a>() -> CreateCommandOption<'a> {
        let add = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "add",
            "Adds a reaction role",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "emoji",
                "The emoji of the reaction role",
            )
            .required(true),
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Role,
                "role",
                "The role to add when the emoji is reacted to",
            )
            .required(true),
        )
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::Channel,
            "channel",
            "The channel the message is in",
        ))
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::String,
            "message_id",
            "The message id of the reaction role message",
        ));

        CreateCommandOption::new(
            CommandOptionType::SubCommandGroup,
            "roles",
            "Adds a reaction role",
        )
        .add_sub_option(add)
    }
}
