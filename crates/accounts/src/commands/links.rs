use serenity::all::{
    CommandInteraction,
    CommandOptionType,
    Context,
    CreateCommandOption,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
};
use sqlx::PgPool;
use zayden_core::as_i64;

use crate::error::Result;
use crate::links::AccountLink;
use crate::provider::Provider;

pub struct LinksCommand;

impl LinksCommand {
    pub fn register() -> CreateCommandOption<'static> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "links",
            "Your linked accounts.",
        )
    }

    pub async fn run(
        ctx: &Context,
        interaction: &CommandInteraction,
        pool: &PgPool,
        dashboard_url: &str,
    ) -> Result<()> {
        let links =
            AccountLink::list_for_user(pool, as_i64(interaction.user().id.get()))
                .await?;

        let content = if links.is_empty() {
            "You have no linked accounts. Use `/link steam` to link one.".to_owned()
        } else {
            let mut lines: Vec<String> = links
                .iter()
                .map(|link| match link.provider {
                    Provider::Steam => link.steam_id().map_or_else(
                        || format!("**Steam**: `{}`", link.external_id),
                        |id| {
                            format!(
                                "**Steam**: `{}` (SteamID64 `{id}`), linked <t:{}:R>",
                                id.account_id(),
                                link.linked_at.as_second()
                            )
                        },
                    ),
                })
                .collect();
            lines.push(format!("Manage links: {dashboard_url}/account"));
            lines.join("\n")
        };

        interaction
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .content(content)
                        .ephemeral(true),
                ),
            )
            .await?;

        Ok(())
    }
}
