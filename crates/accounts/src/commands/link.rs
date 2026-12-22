use serenity::all::{
    CommandInteraction,
    CommandOptionType,
    Context,
    CreateActionRow,
    CreateButton,
    CreateCommand,
    CreateCommandOption,
    CreateComponent,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
};
use zayden_core::parse_subcommand;

use crate::error::{AccountsError, Result};

pub struct LinkCommand;

impl LinkCommand {
    pub fn register() -> CreateCommand<'static> {
        CreateCommand::new("link")
            .description("Link an external game account to your Discord account")
            .add_option(CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "steam",
                "Link your Steam account",
            ))
    }

    pub async fn run(
        ctx: &Context,
        interaction: &CommandInteraction,
        dashboard_url: &str,
    ) -> Result<()> {
        let (name, _) = parse_subcommand(interaction.data.options())?;
        if name != "steam" {
            return Err(AccountsError::Internal(format!(
                "unknown subcommand `{name}`"
            )));
        }

        interaction
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(steam(dashboard_url)),
            )
            .await?;

        Ok(())
    }
}

fn steam(dashboard_url: &str) -> CreateInteractionResponseMessage<'static> {
    CreateInteractionResponseMessage::new()
        .content(
            "Sign in on the dashboard to link your Steam account. Steam confirms you \
             own it; Zayden never sees your password.",
        )
        .components(vec![CreateComponent::ActionRow(CreateActionRow::buttons(
            vec![
                CreateButton::new_link(format!("{dashboard_url}/account/link/steam"))
                    .label("Link Steam"),
            ],
        ))])
        .ephemeral(true)
}
